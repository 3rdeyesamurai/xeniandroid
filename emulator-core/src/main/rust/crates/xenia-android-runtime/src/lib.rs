#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use core::ffi::{c_char, c_void};
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
#[cfg(unix)]
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::Path;
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::Instant;

mod cache_save;
mod host;
mod thread_bins;

pub use adpf_governor::{AdpfGovernor, ThermalTier, XeFramePacingTarget};
pub use audio_pipeline::{AudioEngine, AudioSpscRing, XeAudioConfig, XeAudioStats};
pub use exception_bridge::XeCppFaultHandler;
pub use input_mapper::{InputMapper, XeGamepadState, XeRawMotionAxes};
pub use page_size::{host_page_size, XeWxMapping};
pub use pipeline_cache_store::{PipelineCacheStore, XeCacheIdentity, XeCacheStats};
pub use saf_vfs::SafVfsRegistry;
pub use telemetry_ring::{
    SessionMetadata, TelemetryRing, TelemetryRingHeader, TelemetrySlot, FLAG_SYSMEM_FALLBACK,
    FLAG_THERMAL_MODE, RECORD_KIND_FRAME,
};
pub use writewatch_tracker::{WriteWatchBitmap, XeDirtyRange};
pub use xex_iso_reader::{BlockReader, PrefetchReader, XeTitleMeta};

/// Unified panic-free FFI status codes.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XeStatus {
    /// Not an error: the title stopped but the process must restart before the next launch.
    RestartRequired = 1,
    Ok = 0,
    InvalidArg = -1,
    NotInitialized = -2,
    AlreadyInitialized = -3,
    OutOfMemory = -4,
    IoError = -5,
    PermissionDenied = -6,
    JitWxMappingDenied = -7,
    DriverShaMismatch = -8,
    DriverZipUnsafe = -9,
    DriverElfInvalid = -10,
    DriverLoadFailed = -11,
    CacheCorrupt = -12,
    CacheStorageLow = -13,
    RingFull = -14,
    RingEmpty = -15,
    AudioStreamDisconnected = -16,
    UnsupportedPlatformApi = -17,
    CoreNotLinked = -18,
    InternalError = -99,
}

/// Galaxy Z Fold 7 posture enum.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoldPosture {
    Cover = 0,
    UnfoldedFlat = 1,
    HalfOpenedFlex = 2,
}

/// Single batched per-frame FFI crossing.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct XeFrameMetrics {
    pub frame_index: u64,
    pub frame_time_ns: u64,
    pub cpu_work_ns: u64,
    pub gpu_work_ns: u64,
    pub draw_calls: u32,
    pub gmem_loads: u32,
    pub gmem_stores: u32,
    pub fbo_switches: u32,
    pub shader_compile_stalls: u32,
    pub pipeline_cache_hits: u32,
    pub pipeline_cache_lookups: u32,
    pub jit_cache_used_bytes: u64,
    pub jit_cache_cap_bytes: u64,
}

/// Runtime surface update passed from surface JNI bridge.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
#[allow(clippy::pub_underscore_fields)]
pub struct XeSurfaceUpdate {
    pub native_window_ptr: usize,
    pub width_px: u32,
    pub height_px: u32,
    pub posture: u8,
    pub flex_split_enabled: u8,
    pub _pad: [u8; 2],
}

#[derive(Debug)]
struct RuntimeState {
    app_private_dir: String,
    _cache_dir: String,
    _active_driver_id: String,
    _tu_debug_sysmem: bool,
    active_title_uri: Option<String>,
    /// Duplicate of the registered SAF descriptor behind the launched title's
    /// `/proc/self/fd/<n>` path; held until the next launch or shutdown replaces it.
    #[cfg(unix)]
    #[allow(dead_code)] // held only to keep the descriptor open
    launch_fd: Option<OwnedFd>,
    surface_window_ptr: usize,
    surface_width: u32,
    surface_height: u32,
    posture: FoldPosture,
    flex_split_enabled: bool,
}

static RUNTIME_STATE: OnceLock<RwLock<Option<RuntimeState>>> = OnceLock::new();
/// Base presentation target: the console's maximum rate. The thermal tiers step down from it.
const BASE_TARGET_FPS: u32 = 60;
static GLOBAL_ADPF: AdpfGovernor = AdpfGovernor::new(BASE_TARGET_FPS, false);
static ADPF_INITIALIZED: AtomicBool = AtomicBool::new(false);
static GLOBAL_INPUT: InputMapper = InputMapper::new();
static LAST_ERROR: Mutex<String> = Mutex::new(String::new());
static CLOCK_ANCHOR: OnceLock<Instant> = OnceLock::new();
/// Custom driver handle (`dlopen`) that exports `vkGetInstanceProcAddr`; 0 when none is open.
static CUSTOM_VK_HANDLE: AtomicUsize = AtomicUsize::new(0);
/// Id and handle of the custom driver `xe_turnip_open_vulkan` opened in this process. Taken
/// before the driver manager lock. `xe_rt_probe_vulkan_driver` holds it across the whole probe,
/// including the host's `vkCreateInstance`, so an open or reuse waits for the probe; the host
/// refuses a launch while a probe runs.
static OPEN_CUSTOM: Mutex<Option<(String, usize)>> = Mutex::new(None);
/// Library of the driver in `OPEN_CUSTOM` and its identity before the digest check; written and
/// read only under `OPEN_CUSTOM`.
static OPEN_CUSTOM_LIBRARY: Mutex<Option<(std::path::PathBuf, FileStamp)>> = Mutex::new(None);
/// Set once `xe_vulkan_get_injected_handle` returned a loader: the process keeps that loader.
static HANDLE_HANDED_OUT: AtomicBool = AtomicBool::new(false);
/// Cached system Vulkan loader handle; 0 until first opened.
static SYSTEM_VK_HANDLE: AtomicUsize = AtomicUsize::new(0);
static SYSTEM_VK_OPEN_LOCK: Mutex<()> = Mutex::new(());
static CACHE_SAVE_SCHEDULE: cache_save::PeriodicSchedule = cache_save::PeriodicSchedule::new();
static LAST_AUDIO_UNDERRUNS: AtomicU64 = AtomicU64::new(0);
/// `VK_DRIVER_ID_MESA_TURNIP`.
const VK_DRIVER_ID_MESA_TURNIP: u32 = 18;

/// Monotonic nanoseconds since the first call (the first call happens in `xe_rt_init`).
#[allow(clippy::cast_possible_truncation)]
fn monotonic_ns() -> u64 {
    CLOCK_ANCHOR.get_or_init(Instant::now).elapsed().as_nanos() as u64
}

/// Underruns since the previous HUD sample. Zero when the audio engine is not up yet.
fn audio_underrun_delta() -> u16 {
    let mut stats = XeAudioStats::default();
    let rc = audio_pipeline::xe_audio_get_stats(&raw mut stats);
    if rc != XeStatus::Ok as i32 {
        return 0;
    }
    telemetry_ring::global_ring().note_audio_live();
    let prev = LAST_AUDIO_UNDERRUNS.swap(stats.underrun_count, Ordering::Relaxed);
    u16::try_from(
        stats
            .underrun_count
            .saturating_sub(prev)
            .min(u64::from(u16::MAX)),
    )
    .unwrap_or(u16::MAX)
}

fn pipeline_hit_permille(hits: u32, lookups: u32) -> u16 {
    telemetry_ring::global_ring().note_pipeline_window(hits, lookups);
    if lookups == 0 {
        0
    } else {
        let capped = hits.min(lookups);
        u16::try_from((u64::from(capped) * 1000) / u64::from(lookups)).unwrap_or(1000)
    }
}

fn set_last_error(msg: &str) {
    if let Ok(mut guard) = LAST_ERROR.lock() {
        msg.clone_into(&mut guard);
    }
}

fn clear_last_error() {
    set_last_error("");
}

/// Copies `msg` into `out` as NUL-terminated printable ASCII (other bytes become `?`) and
/// returns the full message length.
fn copy_ascii_message(msg: &str, out: &mut [u8]) -> usize {
    if let Some((last, body)) = out.split_last_mut() {
        for (dst, b) in body.iter_mut().zip(msg.bytes()) {
            *dst = if (0x20..0x7f).contains(&b) { b } else { b'?' };
        }
        let n = msg.len().min(body.len());
        if n < body.len() {
            body[n] = 0;
        } else {
            *last = 0;
        }
    }
    msg.len()
}

/// Value of `TU_DEBUG` with both `sysmem` and `nobin` flags added to whatever is already set.
/// Only Mesa Turnip reads the variable; the stock Qualcomm driver ignores it. The flags follow the
/// memory-architecture paper's Turnip A8xx guidance. Their effect on the Adreno 830 is unverified
/// on device.
fn tu_debug_with_sysmem(existing: Option<&str>) -> String {
    let mut flags: Vec<&str> = existing
        .unwrap_or_default()
        .split(',')
        .filter(|f| !f.is_empty())
        .collect();
    for required in ["sysmem", "nobin"] {
        if !flags.contains(&required) {
            flags.push(required);
        }
    }
    flags.join(",")
}

/// Exports `TU_DEBUG=sysmem,nobin` so Mesa sees it when the driver library is first opened. Only
/// `xe_rt_init` calls it, before the host creates any thread: `setenv` races with `getenv` on
/// native threads.
fn export_tu_debug_sysmem() {
    let merged = tu_debug_with_sysmem(std::env::var("TU_DEBUG").ok().as_deref());
    std::env::set_var("TU_DEBUG", merged);
}

fn describe_host_failure(rc: i32, action: &str) -> String {
    if rc == XeStatus::CoreNotLinked as i32 {
        "the Xenia core is not linked into this build".to_owned()
    } else {
        format!("host {action} failed with status {rc}")
    }
}

fn rt_slot() -> &'static RwLock<Option<RuntimeState>> {
    RUNTIME_STATE.get_or_init(|| RwLock::new(None))
}

static HELLO_MSG: &[u8] = b"hello_from_rust: xenia-android-runtime (M1)\0";

/// M0/M1 smoke-check FFI export.
#[no_mangle]
pub extern "C" fn xe_hello_from_rust() -> *const c_char {
    HELLO_MSG.as_ptr().cast::<c_char>()
}

/// Linux/Android `PATH_MAX` from `<linux/limits.h>`, counting the terminating NUL.
const PATH_MAX_BYTES: usize = 4 * 1024;

/// Android-specific PGO lifecycle flush hook: Android terminates processes without running
/// `atexit` handlers, so instrumented builds (`-Cprofile-generate`) must call this from
/// `onPause`/`onStop` to write `.profraw` traces. Paths of `PATH_MAX_BYTES` or more bytes
/// (no room for the NUL) are rejected with `InvalidArg`.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_rt_flush_pgo_profile(profraw_path_utf8: *const u8, path_len: usize) -> i32 {
    if path_len >= PATH_MAX_BYTES {
        return XeStatus::InvalidArg as i32;
    }
    let Some(path) = read_utf8_arg(profraw_path_utf8, path_len) else {
        return XeStatus::InvalidArg as i32;
    };
    if path.is_empty() || path.contains('\0') {
        return XeStatus::InvalidArg as i32;
    }
    #[cfg(feature = "pgo_instrument")]
    {
        extern "C" {
            fn __llvm_profile_set_filename(name: *const c_char);
            fn __llvm_profile_write_file() -> core::ffi::c_int;
        }
        let Ok(c_path) = std::ffi::CString::new(path) else {
            return XeStatus::InvalidArg as i32;
        };
        // SAFETY: `c_path` is a valid NUL-terminated C string; LLVM profile runtime hooks are linked when `-Cprofile-generate` is active.
        unsafe {
            __llvm_profile_set_filename(c_path.as_ptr());
            if __llvm_profile_write_file() != 0 {
                return XeStatus::IoError as i32;
            }
        }
    }
    XeStatus::Ok as i32
}

/// Control-plane runtime initialization.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_rt_init(
    app_private_dir_utf8: *const u8,
    app_private_dir_len: usize,
    cache_dir_utf8: *const u8,
    cache_dir_len: usize,
    active_driver_id_utf8: *const u8,
    active_driver_id_len: usize,
    tu_debug_sysmem: u8,
) -> i32 {
    let Some(app_dir) = read_utf8_arg(app_private_dir_utf8, app_private_dir_len) else {
        return XeStatus::InvalidArg as i32;
    };
    let Some(cache_dir) = read_utf8_arg(cache_dir_utf8, cache_dir_len) else {
        return XeStatus::InvalidArg as i32;
    };
    let Some(driver_id) = read_utf8_arg(active_driver_id_utf8, active_driver_id_len) else {
        return XeStatus::InvalidArg as i32;
    };

    let sysmem = tu_debug_sysmem != 0;
    let storage_root = format!("{app_dir}/xenia");
    let cache_root = format!("{cache_dir}/xenia");

    let Ok(mut guard) = rt_slot().write() else {
        return XeStatus::InternalError as i32;
    };
    if guard.is_some() {
        return XeStatus::AlreadyInitialized as i32;
    }
    for dir in [&storage_root, &cache_root] {
        if std::fs::create_dir_all(dir).is_err() {
            set_last_error(&format!("cannot create directory {dir}"));
            return XeStatus::IoError as i32;
        }
    }
    clear_last_error();
    if sysmem {
        export_tu_debug_sysmem();
    }
    let _ = monotonic_ns();

    *guard = Some(RuntimeState {
        app_private_dir: app_dir.to_owned(),
        _cache_dir: cache_dir.to_owned(),
        _active_driver_id: driver_id.to_owned(),
        _tu_debug_sysmem: sysmem,
        active_title_uri: None,
        #[cfg(unix)]
        launch_fd: None,
        surface_window_ptr: 0,
        surface_width: 0,
        surface_height: 0,
        posture: FoldPosture::Cover,
        flex_split_enabled: false,
    });

    telemetry_ring::set_session_metadata(initial_session_metadata(sysmem));
    GLOBAL_ADPF.configure(BASE_TARGET_FPS, false);
    ADPF_INITIALIZED.store(true, Ordering::Release);
    drop(guard);

    // The host call runs without the runtime lock.
    let rc = host::start(&storage_root, &cache_root);
    if rc == XeStatus::Ok as i32 || rc == XeStatus::CoreNotLinked as i32 {
        // The selected driver is opened right after init. The in-memory registry starts empty
        // each process, so load `<filesDir>/drivers` now; otherwise that open reports an
        // installed driver as "not installed" and rolls the selection back.
        load_driver_registry();
        return XeStatus::Ok as i32;
    }
    set_last_error(&describe_host_failure(rc, "start"));
    if let Ok(mut guard) = rt_slot().write() {
        *guard = None;
    }
    ADPF_INITIALIZED.store(false, Ordering::Release);
    rc
}

/// Control-plane runtime shutdown.
#[no_mangle]
pub extern "C" fn xe_rt_shutdown() -> i32 {
    let Ok(mut guard) = rt_slot().write() else {
        return XeStatus::InternalError as i32;
    };
    if guard.is_none() {
        return XeStatus::NotInitialized as i32;
    }
    *guard = None;
    clear_last_error();
    ADPF_INITIALIZED.store(false, Ordering::Release);
    let _ = audio_pipeline::xe_audio_shutdown();
    XeStatus::Ok as i32
}

/// Resolves a title key to the host path: a key starting with `/` is a direct host path, any
/// other key must be registered in the SAF fd registry (`raw_fd_of`) and becomes
/// `/proc/self/fd/<fd>`.
fn resolve_launch_path(
    key: &str,
    raw_fd_of: impl FnOnce(&str) -> Option<i32>,
) -> Result<String, &'static str> {
    if key.is_empty() {
        return Err("title key is empty");
    }
    if key.contains('\0') {
        return Err("title key contains a NUL byte");
    }
    if key.starts_with('/') {
        return Ok(key.to_owned());
    }
    raw_fd_of(key)
        .map(|fd| format!("/proc/self/fd/{fd}"))
        .ok_or("title key is neither an absolute path nor a registered document")
}

/// Duplicate of the descriptor registered under a SAF title key (`None` for a direct path or an
/// unregistered key). The duplicate keeps the file open however the registry entry changes.
#[cfg(unix)]
fn dup_registered_fd(key: &str) -> Option<OwnedFd> {
    if key.starts_with('/') {
        return None;
    }
    saf_vfs::global_registry().try_clone_fd(key)
}

fn is_initialized() -> Option<bool> {
    rt_slot().read().ok().map(|g| g.is_some())
}

/// Launches a title (direct host path or registered SAF key) with the merged config TOML.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_rt_launch_title(
    uri_key_utf8: *const u8,
    uri_key_len: usize,
    override_toml_utf8: *const u8,
    override_toml_len: usize,
) -> i32 {
    let invalid = |msg: &str| {
        set_last_error(msg);
        XeStatus::InvalidArg as i32
    };
    let Some(uri_key) = read_utf8_arg(uri_key_utf8, uri_key_len) else {
        return invalid("title key is not valid UTF-8");
    };
    let Some(toml) = read_utf8_arg(override_toml_utf8, override_toml_len) else {
        return invalid("config TOML is not valid UTF-8");
    };
    if toml.contains('\0') {
        return invalid("config TOML contains a NUL byte");
    }
    match is_initialized() {
        Some(true) => {}
        Some(false) => return XeStatus::NotInitialized as i32,
        None => return XeStatus::InternalError as i32,
    }
    #[cfg(unix)]
    let dup_fd = dup_registered_fd(uri_key);
    #[cfg(unix)]
    let lookup = |_key: &str| dup_fd.as_ref().map(AsRawFd::as_raw_fd);
    #[cfg(not(unix))]
    let lookup = |_key: &str| None;
    let path = match resolve_launch_path(uri_key, lookup) {
        Ok(p) => p,
        Err(msg) => return invalid(msg),
    };
    clear_last_error();

    // The host call returns at once but may take its own locks: never hold the runtime lock.
    let rc = host::launch(&path, toml);
    if rc != XeStatus::Ok as i32 {
        if rc == XeStatus::CoreNotLinked as i32 || host::last_error().is_empty() {
            set_last_error(&describe_host_failure(rc, "launch"));
        }
        return rc;
    }
    CACHE_SAVE_SCHEDULE.reset();
    if let Ok(mut guard) = rt_slot().write() {
        if let Some(state) = guard.as_mut() {
            state.active_title_uri = Some(uri_key.to_owned());
            #[cfg(unix)]
            {
                state.launch_fd = dup_fd;
            }
        }
    }
    XeStatus::Ok as i32
}

/// Stops the active title. Returns `RestartRequired` (1) when the process must restart before
/// the next launch. The driver pipeline cache is saved first, waiting at most 1.5 s; the host
/// logs a failed or late save and the stop goes ahead.
#[no_mangle]
pub extern "C" fn xe_rt_stop_title() -> i32 {
    match is_initialized() {
        Some(true) => {}
        Some(false) => return XeStatus::NotInitialized as i32,
        None => return XeStatus::InternalError as i32,
    }
    let _ = host::save_pipeline_cache(cache_save::STOP_TIMEOUT_MS);
    CACHE_SAVE_SCHEDULE.reset();
    let rc = host::stop();
    let ok = XeStatus::Ok as i32;
    let restart = XeStatus::RestartRequired as i32;
    if rc != ok && rc != restart && rc != XeStatus::CoreNotLinked as i32 {
        return rc;
    }
    if let Ok(mut guard) = rt_slot().write() {
        if let Some(state) = guard.as_mut() {
            state.active_title_uri = None;
        }
    }
    if rc == restart {
        restart
    } else {
        ok
    }
}

/// Requests that guest execution and audio output suspend or resume. `Ok` means the host accepted
/// the request; the host parks or releases every guest thread afterwards, and the state change
/// shows in `xe_rt_core_status` (`PAUSED` once parked, the running state once resumed). An
/// accepted pause also queues a driver pipeline cache save.
#[no_mangle]
pub extern "C" fn xe_rt_set_paused(paused: u8) -> i32 {
    let rc = host::set_paused(paused != 0);
    if paused != 0 && rc == XeStatus::Ok as i32 {
        let _ = host::save_pipeline_cache(cache_save::QUEUE_ONLY);
    }
    rc
}

fn require_initialized() -> Result<(), i32> {
    match is_initialized() {
        Some(true) => Ok(()),
        Some(false) => Err(XeStatus::NotInitialized as i32),
        None => Err(XeStatus::InternalError as i32),
    }
}

/// Forwards a touch on the game surface to the host window (guest dialogs).
#[no_mangle]
pub extern "C" fn xe_rt_ui_touch(pointer_id: u32, action: u8, x: f32, y: f32) -> i32 {
    if let Err(status) = require_initialized() {
        return status;
    }
    if action > 3 {
        return XeStatus::InvalidArg as i32;
    }
    host::ui_touch(pointer_id, action, x, y)
}

/// Forwards a virtual-key press or release to the host window (guest dialogs).
#[no_mangle]
pub extern "C" fn xe_rt_ui_key(virtual_key: u16, down: u8) -> i32 {
    if let Err(status) = require_initialized() {
        return status;
    }
    if virtual_key == 0 {
        return XeStatus::InvalidArg as i32;
    }
    host::ui_key(virtual_key, down != 0)
}

/// Forwards one UTF-16 code unit to the focused guest-dialog text field.
#[no_mangle]
pub extern "C" fn xe_rt_ui_char(utf16: u16) -> i32 {
    if let Err(status) = require_initialized() {
        return status;
    }
    if utf16 == 0 {
        return XeStatus::InvalidArg as i32;
    }
    host::ui_char(utf16)
}

/// Writes 1 when a guest dialog has a text field focused, else 0.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_rt_ui_wants_text(out_wants: *mut u8) -> i32 {
    if out_wants.is_null() {
        return XeStatus::InvalidArg as i32;
    }
    if let Err(status) = require_initialized() {
        // SAFETY: out_wants was checked non-null and points to caller-owned storage.
        unsafe {
            *out_wants = 0;
        }
        return status;
    }
    let (rc, wants) = host::ui_wants_text();
    // SAFETY: out_wants was checked non-null and points to caller-owned storage.
    unsafe {
        *out_wants = wants;
    }
    rc
}

/// Sustained 30: the lowest frame cap the governor may return; 0 turns it off.
#[no_mangle]
pub extern "C" fn xe_rt_set_fps_floor(fps_floor: u32) -> i32 {
    match is_initialized() {
        Some(true) => {}
        Some(false) => return XeStatus::NotInitialized as i32,
        None => return XeStatus::InternalError as i32,
    }
    if GLOBAL_ADPF.set_fps_floor(fps_floor) {
        XeStatus::Ok as i32
    } else {
        set_last_error(&format!(
            "fps floor {fps_floor} is neither 0 nor one of 60, 40, 30, 24, 20"
        ));
        XeStatus::InvalidArg as i32
    }
}

/// `(linked ? 0x100 : 0) | XeHostState`; never negative.
#[no_mangle]
pub extern "C" fn xe_rt_core_status() -> i32 {
    if !host::is_linked() {
        return 0;
    }
    let (rc, snapshot) = host::stats();
    if rc == XeStatus::Ok as i32 {
        0x100 | i32::from(snapshot.state)
    } else {
        0x100
    }
}

/// Copies the runtime's last error (or, when it has none, the host's) as NUL-terminated printable
/// ASCII and returns its full length.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_rt_last_error(out_ascii: *mut u8, cap: usize) -> usize {
    let own = LAST_ERROR.lock().map(|g| g.clone()).unwrap_or_default();
    let msg = if own.is_empty() {
        host::last_error()
    } else {
        own
    };
    if out_ascii.is_null() || cap == 0 {
        return msg.len();
    }
    // SAFETY: out_ascii is non-null and the caller guarantees cap writable bytes.
    let out = unsafe { core::slice::from_raw_parts_mut(out_ascii, cap) };
    copy_ascii_message(&msg, out)
}

/// Updates the active native window surface, dimensions, and Fold 7 posture.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_rt_update_surface(update: *const XeSurfaceUpdate) -> i32 {
    if update.is_null() {
        return XeStatus::InvalidArg as i32;
    }
    // SAFETY: update was checked non-null and points to caller-owned XeSurfaceUpdate.
    let u = unsafe { *update };
    {
        let Ok(mut guard) = rt_slot().write() else {
            return XeStatus::InternalError as i32;
        };
        let Some(state) = guard.as_mut() else {
            return XeStatus::NotInitialized as i32;
        };
        state.surface_window_ptr = u.native_window_ptr;
        state.surface_width = u.width_px;
        state.surface_height = u.height_px;
        state.posture = match u.posture {
            1 => FoldPosture::UnfoldedFlat,
            2 => FoldPosture::HalfOpenedFlex,
            _ => FoldPosture::Cover,
        };
        state.flex_split_enabled = u.flex_split_enabled != 0;
    }
    // The host call blocks until its UI thread applied the surface: never under the lock.
    let rc = host::set_surface(u.native_window_ptr, u.width_px, u.height_px);
    if rc == XeStatus::CoreNotLinked as i32 {
        XeStatus::Ok as i32
    } else {
        rc
    }
}

/// Toggles Thermal Mode mid-session without restart.
#[no_mangle]
pub extern "C" fn xe_rt_set_thermal_mode(enabled: u8) -> i32 {
    GLOBAL_ADPF.set_thermal_mode(enabled != 0);
    XeStatus::Ok as i32
}

/// Single batched lock-free per-frame FFI crossing: pushes a 64-byte record into
/// the telemetry ring and queries the ADPF governor for the next frame pacing target.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref, clippy::cast_possible_truncation)]
pub extern "C" fn xe_rt_on_frame_presented(
    metrics: *const XeFrameMetrics,
    out_target: *mut XeFramePacingTarget,
) -> i32 {
    if metrics.is_null() || out_target.is_null() {
        return XeStatus::InvalidArg as i32;
    }
    // SAFETY: metrics was checked non-null.
    let m = unsafe { *metrics };
    // The host reports window averages about twice a second, so the clock is the monotonic
    // wall time, not a sum of frame times: the governor's 30 s dwell keeps real time.
    let now_ns = monotonic_ns();
    let target = GLOBAL_ADPF.step(m.cpu_work_ns.saturating_add(m.gpu_work_ns), now_ns);

    let headroom_x1000 = {
        let scaled = (GLOBAL_ADPF.current_headroom() * 1000.0).clamp(0.0, 2000.0);
        #[allow(clippy::cast_sign_loss)]
        let v = scaled as u16;
        v
    };
    let mut flags = 0u8;
    if GLOBAL_ADPF.thermal_mode() {
        flags |= FLAG_THERMAL_MODE;
    }

    let slot = TelemetrySlot {
        timestamp_ns: now_ns,
        frame_index: m.frame_index,
        frame_time_us: (m.frame_time_ns / 1000).min(u64::from(u32::MAX)) as u32,
        cpu_work_us: (m.cpu_work_ns / 1000).min(u64::from(u32::MAX)) as u32,
        gpu_work_us: (m.gpu_work_ns / 1000).min(u64::from(u32::MAX)) as u32,
        thermal_headroom_x1000: headroom_x1000,
        thermal_tier: target.thermal_tier,
        record_kind: RECORD_KIND_FRAME,
        gmem_loads: m.gmem_loads.min(u32::from(u16::MAX)) as u16,
        gmem_stores: m.gmem_stores.min(u32::from(u16::MAX)) as u16,
        fbo_switches: m.fbo_switches.min(u32::from(u16::MAX)) as u16,
        shader_stalls: m.shader_compile_stalls.min(u32::from(u16::MAX)) as u16,
        audio_underruns_delta: audio_underrun_delta(),
        io_read_stalls_delta: 0,
        jit_cache_used_kib: (m.jit_cache_used_bytes / 1024).min(u64::from(u32::MAX)) as u32,
        pipeline_cache_hit_permille: pipeline_hit_permille(
            m.pipeline_cache_hits,
            m.pipeline_cache_lookups,
        ),
        adpf_target_fps: target.target_fps.min(u32::from(u8::MAX)) as u8,
        flags,
        _reserved: [0; 12],
    };
    let _ = telemetry_ring::global_ring().push(slot);
    if CACHE_SAVE_SCHEDULE.on_frame(now_ns) {
        // Only queues: the host cache worker writes the file.
        let _ = host::save_pipeline_cache(cache_save::QUEUE_ONLY);
    }

    // SAFETY: out_target was checked non-null.
    unsafe {
        *out_target = target;
    }
    XeStatus::Ok as i32
}

/// Exports a diagnostic ZIP (store archive) containing telemetry JSON and runtime info.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_rt_export_diagnostic_zip(
    out_zip_path_utf8: *const u8,
    path_len: usize,
) -> i32 {
    let Some(path_str) = read_utf8_arg(out_zip_path_utf8, path_len) else {
        return XeStatus::InvalidArg as i32;
    };
    if path_str.is_empty() {
        return XeStatus::InvalidArg as i32;
    }

    let ring = telemetry_ring::global_ring();
    let mut records = Vec::new();
    let mut batch = [TelemetrySlot::default(); 64];
    loop {
        let n = ring.pop_batch(&mut batch);
        if n == 0 {
            break;
        }
        records.extend_from_slice(&batch[..n]);
    }
    let meta = telemetry_ring::get_session_metadata();
    let tel_json = telemetry_ring::format_export_json(&meta, &records, ring.dropped_records());
    let info = format!(
        "xenia-fold7-apk diagnostic bundle\nhost_page_size_bytes={}\ndriver={}\ntu_debug_sysmem={}\n",
        host_page_size(),
        meta.driver_name,
        meta.tu_debug_sysmem
    );

    let entries: [(&str, &[u8]); 2] = [
        ("telemetry.json", tel_json.as_bytes()),
        ("runtime_info.txt", info.as_bytes()),
    ];
    match write_store_zip(Path::new(path_str), &entries) {
        Ok(()) => XeStatus::Ok as i32,
        Err(()) => XeStatus::IoError as i32,
    }
}

#[no_mangle]
pub extern "C" fn xe_adpf_init(target_fps: u32, thermal_mode_enabled: u8) -> i32 {
    GLOBAL_ADPF.configure(target_fps, thermal_mode_enabled != 0);
    ADPF_INITIALIZED.store(true, Ordering::Release);
    XeStatus::Ok as i32
}

#[no_mangle]
pub extern "C" fn xe_adpf_set_thermal_mode(enabled: u8) -> i32 {
    GLOBAL_ADPF.set_thermal_mode(enabled != 0);
    XeStatus::Ok as i32
}

#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_adpf_step(
    actual_work_ns: u64,
    now_monotonic_ns: u64,
    out_target: *mut XeFramePacingTarget,
) -> i32 {
    if out_target.is_null() {
        return XeStatus::InvalidArg as i32;
    }
    if !ADPF_INITIALIZED.load(Ordering::Acquire) {
        return XeStatus::NotInitialized as i32;
    }
    let target = GLOBAL_ADPF.step(actual_work_ns, now_monotonic_ns);
    // SAFETY: out_target was checked non-null.
    unsafe {
        *out_target = target;
    }
    XeStatus::Ok as i32
}

#[no_mangle]
pub extern "C" fn xe_adpf_report_thermal_headroom(headroom: f32) -> i32 {
    GLOBAL_ADPF.update_thermal_headroom(headroom);
    XeStatus::Ok as i32
}

#[no_mangle]
pub extern "C" fn xe_adpf_set_degraded(degraded: u8) -> i32 {
    GLOBAL_ADPF.set_degraded_mode(degraded != 0);
    XeStatus::Ok as i32
}

#[no_mangle]
pub extern "C" fn xe_adpf_shutdown() -> i32 {
    ADPF_INITIALIZED.store(false, Ordering::Release);
    XeStatus::Ok as i32
}

#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_input_push_motion(player_idx: u32, raw: *const XeRawMotionAxes) -> i32 {
    if raw.is_null() {
        return XeStatus::InvalidArg as i32;
    }
    // SAFETY: raw was checked non-null.
    let axes = unsafe { *raw };
    if GLOBAL_INPUT.push_motion(player_idx, &axes) {
        XeStatus::Ok as i32
    } else {
        XeStatus::InvalidArg as i32
    }
}

#[no_mangle]
pub extern "C" fn xe_input_push_key(player_idx: u32, key_code: i32, pressed: u8) -> i32 {
    if GLOBAL_INPUT.push_key(player_idx, key_code, pressed != 0) {
        XeStatus::Ok as i32
    } else {
        XeStatus::InvalidArg as i32
    }
}

#[no_mangle]
pub extern "C" fn xe_input_set_connected(player_idx: u32, connected: u8) -> i32 {
    if GLOBAL_INPUT.set_connected(player_idx, connected != 0) {
        XeStatus::Ok as i32
    } else {
        XeStatus::InvalidArg as i32
    }
}

#[no_mangle]
pub extern "C" fn xe_input_connected_mask() -> u32 {
    GLOBAL_INPUT.connected_mask()
}

#[no_mangle]
pub extern "C" fn xe_input_set_mapping(
    player_idx: u32,
    android_keycode: i32,
    xinput_button_mask: u32,
) -> i32 {
    if GLOBAL_INPUT.set_mapping(player_idx, android_keycode, xinput_button_mask) {
        XeStatus::Ok as i32
    } else {
        XeStatus::InvalidArg as i32
    }
}

#[no_mangle]
pub extern "C" fn xe_input_set_deadzone(player_idx: u32, deadzone: f32) -> i32 {
    if GLOBAL_INPUT.set_deadzone(player_idx, deadzone) {
        XeStatus::Ok as i32
    } else {
        XeStatus::InvalidArg as i32
    }
}

#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_driver_list(
    out_json_buf: *mut u8,
    buf_cap: usize,
    out_len: *mut usize,
) -> i32 {
    if out_len.is_null() || (buf_cap > 0 && out_json_buf.is_null()) {
        return XeStatus::InvalidArg as i32;
    }
    load_driver_registry();
    let Ok(guard) = turnip_loader::global_driver_manager().read() else {
        return XeStatus::InternalError as i32;
    };
    let json = guard.list_to_json();
    let bytes = json.as_bytes();
    if bytes.len() > buf_cap {
        // SAFETY: out_len was checked non-null; report required buffer size to caller (CR-m4).
        unsafe {
            *out_len = bytes.len();
        }
        return XeStatus::OutOfMemory as i32;
    }
    if !bytes.is_empty() {
        // SAFETY: out_json_buf is non-null and caller guarantees buf_cap >= bytes.len() writable bytes.
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), out_json_buf, bytes.len());
        }
    }
    // SAFETY: out_len was checked non-null.
    unsafe {
        *out_len = bytes.len();
    }
    XeStatus::Ok as i32
}

/// Imports a user driver package: `xe_driver_import_zip_fd_pinned` with `pinned` 0.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref, clippy::too_many_arguments)]
pub extern "C" fn xe_driver_import_zip_fd(
    zip_fd: i32,
    expected_sha256_utf8: *const u8,
    expected_sha256_len: usize,
    extract_root_utf8: *const u8,
    extract_root_len: usize,
    out_json_buf: *mut u8,
    buf_cap: usize,
    out_len: *mut usize,
) -> i32 {
    xe_driver_import_zip_fd_pinned(
        zip_fd,
        expected_sha256_utf8,
        expected_sha256_len,
        extract_root_utf8,
        extract_root_len,
        0,
        out_json_buf,
        buf_cap,
        out_len,
    )
}

/// Imports a driver package. `pinned` != 0 only for the APK's bundled package, with the SHA-256
/// its asset manifest pins: that driver is `verified` and bundled. Any other package is
/// `unverified`; a SHA-256 the user typed only refuses a mismatch.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref, clippy::too_many_arguments)]
#[cfg_attr(not(unix), allow(unreachable_code, unused_variables))]
pub extern "C" fn xe_driver_import_zip_fd_pinned(
    zip_fd: i32,
    expected_sha256_utf8: *const u8,
    expected_sha256_len: usize,
    extract_root_utf8: *const u8,
    extract_root_len: usize,
    pinned: u8,
    out_json_buf: *mut u8,
    buf_cap: usize,
    out_len: *mut usize,
) -> i32 {
    #[cfg(unix)]
    use std::io::Read as _;
    #[cfg(unix)]
    use std::os::fd::{FromRawFd as _, OwnedFd};

    // Take ownership of zip_fd immediately on entry so NO early error path can leak the FD (CR-M4).
    #[cfg(unix)]
    let owned_fd: Option<OwnedFd> = if zip_fd >= 0 {
        // SAFETY: zip_fd is a non-negative detached POSIX fd transferred to this FFI call.
        Some(unsafe { OwnedFd::from_raw_fd(zip_fd) })
    } else {
        None
    };

    if zip_fd < 0 || out_len.is_null() || (buf_cap > 0 && out_json_buf.is_null()) {
        return XeStatus::InvalidArg as i32;
    }
    let Some(expected_sha) = read_utf8_arg(expected_sha256_utf8, expected_sha256_len) else {
        return XeStatus::InvalidArg as i32;
    };
    let Some(extract_root) = read_utf8_arg(extract_root_utf8, extract_root_len) else {
        return XeStatus::InvalidArg as i32;
    };
    if extract_root.is_empty() {
        return XeStatus::InvalidArg as i32;
    }

    #[cfg(unix)]
    let zip_bytes = {
        let Some(fd) = owned_fd else {
            return XeStatus::InvalidArg as i32;
        };
        let file = File::from(fd);
        let max_bytes = turnip_loader::MAX_UNCOMPRESSED_BYTES;
        let mut buf = Vec::new();
        // Bound read to MAX_UNCOMPRESSED_BYTES + 1 to prevent OOM DoS before ZIP parsing (CR-M4).
        if file.take(max_bytes + 1).read_to_end(&mut buf).is_err() {
            return XeStatus::IoError as i32;
        }
        if (buf.len() as u64) > max_bytes {
            return turnip_loader::DriverError::ZipUnsafe.to_status_code();
        }
        buf
    };
    #[cfg(not(unix))]
    let zip_bytes: Vec<u8> = {
        let _ = zip_fd;
        return XeStatus::IoError as i32;
    };

    let expected_opt = if expected_sha.is_empty() {
        None
    } else {
        Some(expected_sha)
    };
    turnip_loader::clear_load_error();
    let Ok(mut guard) = turnip_loader::global_driver_manager().write() else {
        return XeStatus::InternalError as i32;
    };
    match guard.import_zip_bytes(
        &zip_bytes,
        expected_opt,
        Path::new(extract_root),
        None,
        None,
        "",
        pinned != 0,
    ) {
        Ok(info) => {
            let json = format!(
                "{{\"driver_id\":\"{}\",\"sha256\":\"{}\",\"library\":\"{}\",\"status\":\"{}\"}}",
                turnip_loader::escape_json(&info.driver_id),
                turnip_loader::escape_json(&info.sha256_hex),
                turnip_loader::escape_json(&info.entry_library_name),
                info.status.as_str()
            );
            let bytes = json.as_bytes();
            if bytes.len() > buf_cap {
                // SAFETY: out_len was checked non-null; report required buffer size (CR-m4).
                unsafe {
                    *out_len = bytes.len();
                }
                return XeStatus::OutOfMemory as i32;
            }
            if !bytes.is_empty() {
                // SAFETY: out_json_buf is non-null and caller guarantees buf_cap >= bytes.len() writable bytes.
                unsafe {
                    core::ptr::copy_nonoverlapping(bytes.as_ptr(), out_json_buf, bytes.len());
                }
            }
            // SAFETY: out_len was checked non-null.
            unsafe {
                *out_len = bytes.len();
            }
            XeStatus::Ok as i32
        }
        Err(e) => driver_failure(e, "the driver package was refused"),
    }
}

/// Status of a registry failure; its reason (or `fallback`) goes to `xe_rt_last_error`.
fn driver_failure(e: turnip_loader::DriverError, fallback: &str) -> i32 {
    let reason = turnip_loader::last_load_error();
    set_last_error(if reason.is_empty() { fallback } else { &reason });
    e.to_status_code()
}

#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_driver_select(driver_id_utf8: *const u8, driver_id_len: usize) -> i32 {
    let Some(id) = read_utf8_arg(driver_id_utf8, driver_id_len) else {
        return XeStatus::InvalidArg as i32;
    };
    load_driver_registry();
    let Ok(mut guard) = turnip_loader::global_driver_manager().write() else {
        return XeStatus::InternalError as i32;
    };
    match guard.select_active(id) {
        Ok(()) => XeStatus::Ok as i32,
        Err(e) => e.to_status_code(),
    }
}

#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_driver_delete(driver_id_utf8: *const u8, driver_id_len: usize) -> i32 {
    let Some(id) = read_utf8_arg(driver_id_utf8, driver_id_len) else {
        return XeStatus::InvalidArg as i32;
    };
    turnip_loader::clear_load_error();
    load_driver_registry();
    let Ok(mut guard) = turnip_loader::global_driver_manager().write() else {
        return XeStatus::InternalError as i32;
    };
    match guard.delete(id) {
        Ok(()) => XeStatus::Ok as i32,
        Err(e) => driver_failure(e, "the driver could not be deleted"),
    }
}

/// Opens the driver's Vulkan library. `enable_sysmem_fallback` is recorded in the driver manager,
/// but the `TU_DEBUG` environment variable is exported only by `xe_rt_init`, so a changed toggle
/// reaches Mesa at the next process start.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_turnip_open_vulkan(
    driver_id_utf8: *const u8,
    driver_id_len: usize,
    native_lib_dir_utf8: *const u8,
    native_lib_dir_len: usize,
    enable_sysmem_fallback: u8,
    out_dlopen_handle: *mut *mut c_void,
) -> i32 {
    if out_dlopen_handle.is_null() {
        return XeStatus::InvalidArg as i32;
    }
    let Some(driver_id) = read_utf8_arg(driver_id_utf8, driver_id_len) else {
        return XeStatus::InvalidArg as i32;
    };
    let native_lib_dir = read_utf8_arg(native_lib_dir_utf8, native_lib_dir_len)
        .filter(|s| !s.is_empty())
        .map(Path::new);
    turnip_loader::clear_load_error();
    load_driver_registry();
    let Ok(mut open_custom) = OPEN_CUSTOM.lock() else {
        return XeStatus::InternalError as i32;
    };
    let Ok(mut guard) = turnip_loader::global_driver_manager().write() else {
        return XeStatus::InternalError as i32;
    };
    let property = custom_driver_property();
    if let Some(reason) = turnip_loader::adrenotools::kill_switch_reason(property.as_deref()) {
        guard.rollback_to_device_driver();
        set_last_error(reason);
        return XeStatus::DriverLoadFailed as i32;
    }
    let requested = if driver_id.is_empty() {
        guard.active_driver_id().unwrap_or_default().to_owned()
    } else {
        driver_id.to_owned()
    };
    let open = open_custom.as_ref().map(|(id, h)| (id.as_str(), *h));
    match open_gate(HANDLE_HANDED_OUT.load(Ordering::Acquire), open, &requested) {
        OpenGate::Load => {}
        OpenGate::Reuse(handle) => {
            // SAFETY: out_dlopen_handle was checked non-null.
            unsafe {
                *out_dlopen_handle = handle as *mut c_void;
            }
            clear_last_error();
            return XeStatus::Ok as i32;
        }
        OpenGate::Refuse => {
            // The selection stays for the next process start.
            set_last_error(LOADER_IN_USE_REASON);
            return XeStatus::AlreadyInitialized as i32;
        }
    }
    // Taken before the digest check, so any later change shows at the probe.
    let library = guard
        .list()
        .into_iter()
        .find(|d| d.driver_id == requested)
        .and_then(|d| file_stamp(&d.entry_library_path).map(|s| (d.entry_library_path, s)));
    match guard.open_with_loader(driver_id, enable_sysmem_fallback != 0, |info| {
        turnip_loader::open_driver_loader(info, native_lib_dir)
    }) {
        Ok(handle) => {
            // The handle stays open for the process lifetime: Vulkan objects created through it
            // reference the library, and the host does not report when it is done.
            CUSTOM_VK_HANDLE.store(handle as usize, Ordering::Release);
            let opened = guard.active_driver_id().unwrap_or(&requested).to_owned();
            if let Some(info) = guard.list().into_iter().find(|d| d.driver_id == opened) {
                record_session_driver_digest(&info);
            }
            if let Ok(mut slot) = OPEN_CUSTOM_LIBRARY.lock() {
                *slot = library;
            }
            *open_custom = Some((opened, handle as usize));
            clear_last_error();
            // SAFETY: out_dlopen_handle was checked non-null.
            unsafe {
                *out_dlopen_handle = handle;
            }
            XeStatus::Ok as i32
        }
        // Never left empty: xe_rt_last_error would then report the host's last failure, which
        // has nothing to do with this driver.
        Err(e) => driver_failure(e, "the driver could not be loaded"),
    }
}

const LOADER_IN_USE_REASON: &str =
    "a Vulkan loader is already in use in this process; restart the app to change drivers";

/// Loads `<app private dir>/drivers/.driver-registry.json` into the process-wide manager.
/// No-op until `xe_rt_init` has stored the app directory. Safe to call more than once.
fn load_driver_registry() {
    let root = {
        let Ok(guard) = rt_slot().read() else {
            return;
        };
        let Some(state) = guard.as_ref() else {
            return;
        };
        Path::new(&state.app_private_dir).join("drivers")
    };
    if let Ok(mut guard) = turnip_loader::global_driver_manager().write() {
        guard.ensure_loaded_from_root(&root);
    }
}

/// `debug.xf7.custom_driver`; a test may stand in for it.
fn custom_driver_property() -> Option<String> {
    #[cfg(test)]
    if let Some(value) = tests::PROPERTY.lock().ok().and_then(|p| p.clone()) {
        return Some(value);
    }
    turnip_loader::adrenotools::custom_driver_property()
}

/// What identifies one version of a file: device, inode, size, and modification and
/// status-change times (`ctime` also moves when `mtime` is reset with `utimensat`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    dev: u64,
    ino: u64,
    len: u64,
    mtime_ns: i128,
    ctime_ns: i128,
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        Some(FileStamp {
            dev: meta.dev(),
            ino: meta.ino(),
            len: meta.size(),
            mtime_ns: i128::from(meta.mtime()) * 1_000_000_000 + i128::from(meta.mtime_nsec()),
            ctime_ns: i128::from(meta.ctime()) * 1_000_000_000 + i128::from(meta.ctime_nsec()),
        })
    }
    #[cfg(not(unix))]
    {
        let nanos = |t: std::io::Result<std::time::SystemTime>| -> Option<i128> {
            let since = t.ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
            i128::try_from(since.as_nanos()).ok()
        };
        Some(FileStamp {
            dev: 0,
            ino: 0,
            len: meta.len(),
            mtime_ns: nanos(meta.modified())?,
            ctime_ns: nanos(meta.created()).unwrap_or_default(),
        })
    }
}

/// The reason to drop the open custom driver `id` when its library is no longer the file that
/// was checked before loading. Fails closed: a library with no recorded or readable stamp
/// counts as changed.
fn changed_library_reason(id: &str) -> Option<String> {
    let unchanged = OPEN_CUSTOM_LIBRARY.lock().is_ok_and(|slot| {
        slot.as_ref()
            .is_some_and(|(path, stamp)| file_stamp(path) == Some(*stamp))
    });
    (!unchanged).then(|| {
        format!("driver {id} did not load: its library changed on disk after it was checked")
    })
}

#[derive(Debug, PartialEq, Eq)]
enum OpenGate {
    Load,
    /// The requested driver is already open: hand out the same handle.
    Reuse(usize),
    /// Another loader is open or already handed out.
    Refuse,
}

/// Contract step 2 of `xe_turnip_open_vulkan`: one Vulkan loader per process.
fn open_gate(handed_out: bool, open: Option<(&str, usize)>, requested: &str) -> OpenGate {
    match open {
        Some((id, handle)) if id == requested => OpenGate::Reuse(handle),
        Some(_) => OpenGate::Refuse,
        None if handed_out => OpenGate::Refuse,
        None => OpenGate::Load,
    }
}

/// Reports the driver behind the injected loader as JSON; a custom driver that turns out not to
/// be Turnip is dropped (contract section 1).
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_rt_probe_vulkan_driver(
    out_json_buf: *mut u8,
    buf_cap: usize,
    out_len: *mut usize,
) -> i32 {
    if out_len.is_null() || (buf_cap > 0 && out_json_buf.is_null()) {
        return XeStatus::InvalidArg as i32;
    }
    match is_initialized() {
        Some(true) => {}
        Some(false) => return XeStatus::NotInitialized as i32,
        None => return XeStatus::InternalError as i32,
    }
    let Ok(mut open_custom) = OPEN_CUSTOM.lock() else {
        return XeStatus::InternalError as i32;
    };
    let requested = open_custom.as_ref().map(|(id, _)| id.clone());
    let changed = || {
        requested
            .as_deref()
            .and_then(changed_library_reason)
            .map(|reason| ProbeOutcome {
                status: XeStatus::DriverLoadFailed as i32,
                json: None,
                reason: Some(reason),
                drop_custom: true,
            })
    };
    let mut info = host::XeVulkanDriverInfo::default();
    let outcome = changed().unwrap_or_else(|| {
        let (rc, probed) = host::probe_vulkan();
        info = probed;
        info.custom_loader = u8::from(requested.is_some());
        // The library may have been swapped while the probe ran; what was probed is then unknown.
        changed().unwrap_or_else(|| {
            let host_error = if rc == XeStatus::Ok as i32 {
                String::new()
            } else {
                host::last_error()
            };
            probe_outcome(rc, &info, requested.as_deref(), &host_error)
        })
    });

    let json_len = outcome.json.as_ref().map_or(0, String::len);
    if json_len > buf_cap {
        // SAFETY: out_len was checked non-null. Nothing changed yet: the caller retries.
        unsafe {
            *out_len = json_len;
        }
        return XeStatus::OutOfMemory as i32;
    }
    if let Some(json) = &outcome.json {
        // SAFETY: json_len <= buf_cap, so out_json_buf is non-null with json_len writable bytes.
        unsafe {
            core::ptr::copy_nonoverlapping(json.as_ptr(), out_json_buf, json_len);
        }
    }
    // SAFETY: out_len was checked non-null.
    unsafe {
        *out_len = json_len;
    }

    if outcome.drop_custom {
        CUSTOM_VK_HANDLE.store(0, Ordering::Release);
        *open_custom = None;
        if let Ok(mut slot) = OPEN_CUSTOM_LIBRARY.lock() {
            *slot = None;
        }
        if let Ok(mut guard) = turnip_loader::global_driver_manager().write() {
            guard.rollback_to_device_driver();
        }
        name_session_system_driver();
    }
    match &outcome.reason {
        Some(reason) => set_last_error(reason),
        None => clear_last_error(),
    }
    if outcome.status == XeStatus::Ok as i32 {
        name_session_driver(&info);
    }
    outcome.status
}

#[derive(Debug, PartialEq, Eq)]
struct ProbeOutcome {
    status: i32,
    json: Option<String>,
    reason: Option<String>,
    drop_custom: bool,
}

/// What `xe_rt_probe_vulkan_driver` reports for the host's probe result `rc`.
fn probe_outcome(
    rc: i32,
    info: &host::XeVulkanDriverInfo,
    custom_requested: Option<&str>,
    host_error: &str,
) -> ProbeOutcome {
    let outcome = |status: XeStatus, json, reason, drop_custom| ProbeOutcome {
        status: status as i32,
        json,
        reason,
        drop_custom,
    };
    if rc == XeStatus::Ok as i32 {
        let json = Some(probe_json(info, custom_requested));
        return match custom_requested {
            Some(id) if info.driver_id != VK_DRIVER_ID_MESA_TURNIP => outcome(
                XeStatus::DriverLoadFailed,
                json,
                Some(format!(
                    "driver {id} did not load: the Vulkan driver in use is \"{}\" (driverID {}), not Turnip",
                    host::driver_info_text(&info.driver_name),
                    info.driver_id
                )),
                true,
            ),
            _ => outcome(XeStatus::Ok, json, None, false),
        };
    }
    if rc == XeStatus::AlreadyInitialized as i32 {
        let reason = "the Vulkan driver cannot be probed while a title is running";
        return ProbeOutcome {
            status: rc,
            json: None,
            reason: Some(reason.to_owned()),
            drop_custom: false,
        };
    }
    if rc == XeStatus::CoreNotLinked as i32 {
        return ProbeOutcome {
            status: rc,
            json: None,
            reason: Some(describe_host_failure(rc, "probe")),
            drop_custom: false,
        };
    }
    let cause = match host_error {
        "no Vulkan physical device" => "no Vulkan device found".to_owned(),
        "" => format!("the Vulkan probe failed with status {rc}"),
        other => other.to_owned(),
    };
    match custom_requested {
        Some(id) => outcome(
            XeStatus::DriverLoadFailed,
            None,
            Some(format!("driver {id} did not load: {cause}")),
            true,
        ),
        None => ProbeOutcome {
            status: rc,
            json: None,
            reason: Some(format!("the Vulkan driver did not load: {cause}")),
            drop_custom: false,
        },
    }
}

/// The probe JSON of contract section 1, fields in contract order.
fn probe_json(info: &host::XeVulkanDriverInfo, custom_requested: Option<&str>) -> String {
    let text = |field| turnip_loader::escape_json(&host::driver_info_text(field));
    let requested = custom_requested.map_or_else(
        || "null".to_owned(),
        |id| format!("\"{}\"", turnip_loader::escape_json(id)),
    );
    let matches = custom_requested.is_none() || info.driver_id == VK_DRIVER_ID_MESA_TURNIP;
    format!(
        "{{\"driver_id\":{},\"driver_name\":\"{}\",\"driver_info\":\"{}\",\"driver_version\":{},\"api_version\":{},\"vendor_id\":{},\"device_id\":{},\"device_name\":\"{}\",\"custom_loader\":{},\"custom_requested\":{},\"matches\":{}}}",
        info.driver_id,
        text(&info.driver_name),
        text(&info.driver_info),
        info.driver_version,
        info.api_version,
        info.vendor_id,
        info.device_id,
        text(&info.device_name),
        info.custom_loader != 0,
        requested,
        matches
    )
}

/// Name the telemetry session gives the device's own Vulkan driver.
const SYSTEM_VULKAN_DRIVER: &str = "System Vulkan driver";

/// Session metadata for a runtime start. The device's own driver renders until a selected driver
/// has been opened (`xe_turnip_open_vulkan`), so a driver that is only selected is never named.
/// A driver opened earlier in this process stays open and stays named.
fn initial_session_metadata(sysmem: bool) -> SessionMetadata {
    let mut meta = SessionMetadata {
        host_page_size_bytes: host_page_size(),
        tu_debug_sysmem: sysmem,
        driver_name: SYSTEM_VULKAN_DRIVER.to_owned(),
        driver_status: "Unverified".to_owned(),
        ..SessionMetadata::default()
    };
    if CUSTOM_VK_HANDLE.load(Ordering::Acquire) != 0 {
        let open = telemetry_ring::get_session_metadata();
        meta.driver_name = open.driver_name;
        meta.driver_sha256 = open.driver_sha256;
        meta.driver_status = open.driver_status;
    }
    meta
}

/// Names the session driver `<driver_name> (<driver_info>)` once the probe confirmed it.
fn name_session_driver(info: &host::XeVulkanDriverInfo) {
    let name = host::driver_info_text(&info.driver_name);
    let detail = host::driver_info_text(&info.driver_info);
    let mut meta = telemetry_ring::get_session_metadata();
    meta.driver_name = format!("{name} ({detail})");
    telemetry_ring::set_session_metadata(meta);
}

/// Forgets a dropped custom driver: the device's own driver renders.
fn name_session_system_driver() {
    let defaults = SessionMetadata::default();
    let mut meta = telemetry_ring::get_session_metadata();
    SYSTEM_VULKAN_DRIVER.clone_into(&mut meta.driver_name);
    meta.driver_sha256 = defaults.driver_sha256;
    "Unverified".clone_into(&mut meta.driver_status);
    telemetry_ring::set_session_metadata(meta);
}

/// Records the opened package's digest and status; the probe names the driver.
fn record_session_driver_digest(info: &turnip_loader::DriverInfo) {
    let mut meta = telemetry_ring::get_session_metadata();
    // The export contract takes 64 lower-case hex digits; any other digest keeps the zero filler.
    if info.sha256_hex.len() == 64 && info.sha256_hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        meta.driver_sha256 = info.sha256_hex.to_ascii_lowercase();
    }
    let verified = info.status == turnip_loader::DriverVerifyStatus::Verified;
    if verified { "Verified" } else { "Unverified" }.clone_into(&mut meta.driver_status);
    telemetry_ring::set_session_metadata(meta);
}

/// The system Vulkan loader, opened once at run time (never linked).
fn system_vulkan_handle() -> *mut c_void {
    let cached = SYSTEM_VK_HANDLE.load(Ordering::Acquire);
    if cached != 0 {
        return cached as *mut c_void;
    }
    let Ok(_open) = SYSTEM_VK_OPEN_LOCK.lock() else {
        return core::ptr::null_mut();
    };
    let cached = SYSTEM_VK_HANDLE.load(Ordering::Acquire);
    if cached != 0 {
        return cached as *mut c_void;
    }
    if let Ok(handle) = turnip_loader::open_system_vulkan_loader() {
        SYSTEM_VK_HANDLE.store(handle as usize, Ordering::Release);
        handle
    } else {
        set_last_error(&turnip_loader::last_load_error());
        core::ptr::null_mut()
    }
}

/// `dlopen` handle that exports `vkGetInstanceProcAddr`: the opened custom driver when it is a
/// usable loader, otherwise the Android system loader.
#[no_mangle]
pub extern "C" fn xe_vulkan_get_injected_handle() -> *mut c_void {
    let custom = CUSTOM_VK_HANDLE.load(Ordering::Acquire);
    let custom_state = (custom != 0).then_some(true);
    let handle = match turnip_loader::select_loader_source(custom_state) {
        turnip_loader::LoaderSource::CustomDriver => custom as *mut c_void,
        turnip_loader::LoaderSource::SystemLoader => system_vulkan_handle(),
    };
    if !handle.is_null() {
        HANDLE_HANDED_OUT.store(true, Ordering::Release);
    }
    handle
}

/// 1 when [`xe_vulkan_get_injected_handle`] hands out a selected custom driver, else 0.
#[no_mangle]
pub extern "C" fn xe_vulkan_custom_driver_active() -> u8 {
    u8::from(CUSTOM_VK_HANDLE.load(Ordering::Acquire) != 0)
}

/// `vkGetInstanceProcAddr` of the injected handle (null when none can be opened).
#[no_mangle]
pub extern "C" fn xe_vulkan_get_instance_proc_addr() -> *mut c_void {
    turnip_loader::instance_proc_addr(xe_vulkan_get_injected_handle())
}

#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_input_poll_state(player_idx: u32, out_state: *mut XeGamepadState) -> i32 {
    if out_state.is_null() {
        return XeStatus::InvalidArg as i32;
    }
    let Some(st) = GLOBAL_INPUT.poll_state(player_idx) else {
        return XeStatus::InvalidArg as i32;
    };
    // SAFETY: out_state was checked non-null.
    unsafe {
        *out_state = st;
    }
    XeStatus::Ok as i32
}

#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_saf_register_fd(
    uri_key_utf8: *const u8,
    uri_key_len: usize,
    detached_fd: i32,
    size_bytes: u64,
) -> i32 {
    #[cfg(unix)]
    {
        let Some(uri_key) = read_utf8_arg(uri_key_utf8, uri_key_len) else {
            let _ = saf_vfs::saf_register_fd("", detached_fd, size_bytes);
            return XeStatus::InvalidArg as i32;
        };
        saf_vfs::saf_register_fd(uri_key, detached_fd, size_bytes)
    }
    #[cfg(not(unix))]
    {
        let _ = (uri_key_utf8, uri_key_len, detached_fd, size_bytes);
        XeStatus::IoError as i32
    }
}

#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_saf_unregister_fd(uri_key_utf8: *const u8, uri_key_len: usize) -> i32 {
    let Some(uri_key) = read_utf8_arg(uri_key_utf8, uri_key_len) else {
        return XeStatus::InvalidArg as i32;
    };
    saf_vfs::saf_unregister_fd(uri_key)
}

#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_saf_resolve_handle(
    uri_key_utf8: *const u8,
    uri_key_len: usize,
    out_handle: *mut u64,
) -> i32 {
    if out_handle.is_null() {
        return XeStatus::InvalidArg as i32;
    }
    let Some(uri_key) = read_utf8_arg(uri_key_utf8, uri_key_len) else {
        return XeStatus::InvalidArg as i32;
    };
    let Some(h) = saf_vfs::global_registry().resolve_handle(uri_key) else {
        return XeStatus::NotInitialized as i32;
    };
    // SAFETY: out_handle was checked non-null.
    unsafe {
        *out_handle = h;
    }
    XeStatus::Ok as i32
}

struct SafBlockReader {
    fd_handle: u64,
}

impl BlockReader for SafBlockReader {
    fn read_at(&self, offset: u64, dst: &mut [u8]) -> Result<usize, i32> {
        #[cfg(unix)]
        {
            saf_vfs::global_registry().pread(self.fd_handle, offset, dst)
        }
        #[cfg(not(unix))]
        {
            let _ = (offset, dst);
            Err(XeStatus::IoError as i32)
        }
    }

    fn size_bytes(&self) -> u64 {
        saf_vfs::global_registry()
            .size_bytes(self.fd_handle)
            .unwrap_or(0)
    }
}

static READER_TABLE: OnceLock<RwLock<HashMap<usize, Mutex<PrefetchReader<SafBlockReader>>>>> =
    OnceLock::new();
static NEXT_READER_HANDLE: AtomicUsize = AtomicUsize::new(1);

fn reader_table() -> &'static RwLock<HashMap<usize, Mutex<PrefetchReader<SafBlockReader>>>> {
    READER_TABLE.get_or_init(|| RwLock::new(HashMap::new()))
}

#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_reader_probe(fd_handle: u64, out_meta: *mut XeTitleMeta) -> i32 {
    if out_meta.is_null() {
        return XeStatus::InvalidArg as i32;
    }
    let meta = xex_iso_reader::probe_title(&SafBlockReader { fd_handle });
    // SAFETY: out_meta was checked non-null.
    unsafe {
        *out_meta = meta;
    }
    XeStatus::Ok as i32
}

#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_reader_open(
    fd_handle: u64,
    prefetch_bytes: usize,
    out_reader_handle: *mut usize,
) -> i32 {
    if out_reader_handle.is_null() || prefetch_bytes > xex_iso_reader::MAX_PREFETCH_BYTES {
        return XeStatus::InvalidArg as i32;
    }
    if saf_vfs::global_registry().size_bytes(fd_handle).is_none() {
        return XeStatus::NotInitialized as i32;
    }
    let reader = PrefetchReader::open(SafBlockReader { fd_handle }, prefetch_bytes);
    let handle = NEXT_READER_HANDLE.fetch_add(1, Ordering::Relaxed);
    let Ok(mut guard) = reader_table().write() else {
        return XeStatus::InternalError as i32;
    };
    guard.insert(handle, Mutex::new(reader));
    // SAFETY: out_reader_handle was checked non-null.
    unsafe {
        *out_reader_handle = handle;
    }
    XeStatus::Ok as i32
}

#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_reader_read_at(
    reader_handle: usize,
    offset: u64,
    dst: *mut u8,
    len: usize,
    out_bytes_read: *mut usize,
) -> i32 {
    if out_bytes_read.is_null() || (len > 0 && dst.is_null()) {
        return XeStatus::InvalidArg as i32;
    }
    let Ok(guard) = reader_table().read() else {
        return XeStatus::InternalError as i32;
    };
    let Some(entry) = guard.get(&reader_handle) else {
        return XeStatus::NotInitialized as i32;
    };
    let Ok(mut reader) = entry.lock() else {
        return XeStatus::InternalError as i32;
    };
    let slice = if len == 0 {
        &mut []
    } else {
        // SAFETY: dst is non-null and caller guarantees len writable bytes.
        unsafe { core::slice::from_raw_parts_mut(dst, len) }
    };
    match reader.read_at(offset, slice) {
        Ok(n) => {
            // SAFETY: out_bytes_read was checked non-null.
            unsafe {
                *out_bytes_read = n;
            }
            XeStatus::Ok as i32
        }
        Err(status) => status,
    }
}

#[no_mangle]
pub extern "C" fn xe_reader_close(reader_handle: usize) -> i32 {
    let Ok(mut guard) = reader_table().write() else {
        return XeStatus::InternalError as i32;
    };
    if guard.remove(&reader_handle).is_some() {
        XeStatus::Ok as i32
    } else {
        XeStatus::NotInitialized as i32
    }
}

fn read_utf8_arg<'a>(ptr: *const u8, len: usize) -> Option<&'a str> {
    if len == 0 {
        return Some("");
    }
    if ptr.is_null() {
        return None;
    }
    // SAFETY: ptr is non-null and caller guarantees len readable bytes.
    let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
    core::str::from_utf8(bytes).ok()
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

#[allow(clippy::cast_possible_truncation)]
fn write_store_zip(path: &Path, entries: &[(&str, &[u8])]) -> Result<(), ()> {
    let mut file = File::create(path).map_err(|_| ())?;
    let mut central_dir = Vec::new();
    let mut offset = 0u32;

    for &(name, data) in entries {
        let name_bytes = name.as_bytes();
        let crc = crc32_ieee(data);
        let size = data.len() as u32;
        let name_len = name_bytes.len() as u16;

        let mut lfh = Vec::with_capacity(30 + name_bytes.len());
        lfh.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        lfh.extend_from_slice(&20u16.to_le_bytes());
        lfh.extend_from_slice(&0u16.to_le_bytes());
        lfh.extend_from_slice(&0u16.to_le_bytes());
        lfh.extend_from_slice(&0u16.to_le_bytes());
        lfh.extend_from_slice(&0u16.to_le_bytes());
        lfh.extend_from_slice(&crc.to_le_bytes());
        lfh.extend_from_slice(&size.to_le_bytes());
        lfh.extend_from_slice(&size.to_le_bytes());
        lfh.extend_from_slice(&name_len.to_le_bytes());
        lfh.extend_from_slice(&0u16.to_le_bytes());
        lfh.extend_from_slice(name_bytes);
        file.write_all(&lfh).map_err(|_| ())?;
        file.write_all(data).map_err(|_| ())?;

        central_dir.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central_dir.extend_from_slice(&20u16.to_le_bytes());
        central_dir.extend_from_slice(&20u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&crc.to_le_bytes());
        central_dir.extend_from_slice(&size.to_le_bytes());
        central_dir.extend_from_slice(&size.to_le_bytes());
        central_dir.extend_from_slice(&name_len.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes());
        central_dir.extend_from_slice(&0u32.to_le_bytes());
        central_dir.extend_from_slice(&offset.to_le_bytes());
        central_dir.extend_from_slice(name_bytes);

        offset = offset.wrapping_add(lfh.len() as u32 + size);
    }

    let cd_size = central_dir.len() as u32;
    let count = entries.len() as u16;
    file.write_all(&central_dir).map_err(|_| ())?;

    let mut eocd = Vec::with_capacity(22);
    eocd.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    eocd.extend_from_slice(&count.to_le_bytes());
    eocd.extend_from_slice(&count.to_le_bytes());
    eocd.extend_from_slice(&cd_size.to_le_bytes());
    eocd.extend_from_slice(&offset.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    file.write_all(&eocd).map_err(|_| ())?;
    file.sync_all().map_err(|_| ())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::ffi::CStr;

    /// Serializes tests that use the process-global runtime state.
    static RT_TEST_LOCK: Mutex<()> = Mutex::new(());

    /// `Some(value)` stands in for `debug.xf7.custom_driver`; set only under `RT_TEST_LOCK`.
    pub(super) static PROPERTY: Mutex<Option<String>> = Mutex::new(None);

    #[cfg(not(target_os = "android"))]
    #[test]
    fn stop_saves_the_pipeline_cache_within_the_budget_before_stopping() {
        let _serial = RT_TEST_LOCK.lock().expect("test lock");
        init_rt("stop_save", 0);
        host::seam::reset();
        assert_eq!(xe_rt_stop_title(), XeStatus::Ok as i32);
        assert_eq!(
            host::seam::take_calls(),
            ["save_pipeline_cache(1500)", "stop"]
        );

        // A failed or late save never holds the stop back.
        host::seam::script("save_pipeline_cache", XeStatus::IoError as i32);
        host::seam::script("stop", XeStatus::RestartRequired as i32);
        assert_eq!(xe_rt_stop_title(), XeStatus::RestartRequired as i32);
        assert_eq!(
            host::seam::take_calls(),
            ["save_pipeline_cache(1500)", "stop"]
        );
        host::seam::reset();
        assert_eq!(xe_rt_shutdown(), XeStatus::Ok as i32);
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn only_an_accepted_pause_queues_a_save_and_never_waits() {
        let _serial = RT_TEST_LOCK.lock().expect("test lock");
        host::seam::reset();
        assert_eq!(xe_rt_set_paused(1), XeStatus::CoreNotLinked as i32);
        assert_eq!(host::seam::take_calls(), ["set_paused(1)"]);

        host::seam::script("set_paused", XeStatus::Ok as i32);
        assert_eq!(xe_rt_set_paused(1), XeStatus::Ok as i32);
        assert_eq!(
            host::seam::take_calls(),
            ["set_paused(1)", "save_pipeline_cache(0)"]
        );
        assert_eq!(xe_rt_set_paused(0), XeStatus::Ok as i32);
        assert_eq!(host::seam::take_calls(), ["set_paused(0)"]);
        host::seam::reset();
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn the_kill_switch_rolls_back_through_xe_turnip_open_vulkan() {
        let _serial = RT_TEST_LOCK.lock().expect("test lock");
        let root = std::env::temp_dir().join(format!("xf7_rt_kill_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let library = root.join("ks").join("vulkan.ad08xx.so");
        std::fs::create_dir_all(library.parent().expect("dir")).expect("mkdir");
        std::fs::write(&library, b"\x7fELF").expect("library");
        std::fs::write(
            root.join(".driver-registry.json"),
            "{\n  \"active_driver_id\": \"ks\",\n  \"last_known_good_id\": \"\",\n  \"drivers\": [\n    {\"driver_id\":\"ks\",\"display_name\":\"ks\",\"sha256\":\"\",\"mesa_commit\":\"\",\"library\":\"vulkan.ad08xx.so\",\"library_sha256\":\"\",\"status\":\"unverified\",\"bundled\":false}\n  ]\n}\n",
        )
        .expect("registry");
        {
            let mut guard = turnip_loader::global_driver_manager()
                .write()
                .expect("manager");
            guard.rollback_to_device_driver();
            guard.ensure_loaded_from_root(&root);
            assert_eq!(guard.active_driver_id(), Some("ks"));
        }
        *PROPERTY.lock().expect("lock") = Some("0".to_owned());
        host::seam::reset();

        let mut handle = core::ptr::null_mut();
        let rc = xe_turnip_open_vulkan(b"".as_ptr(), 0, core::ptr::null(), 0, 0, &raw mut handle);
        *PROPERTY.lock().expect("lock") = None;
        assert_eq!(rc, XeStatus::DriverLoadFailed as i32);
        assert!(handle.is_null());
        assert_eq!(
            last_error_text(),
            turnip_loader::adrenotools::kill_switch_reason(Some("0")).expect("reason")
        );
        assert!(host::seam::take_calls().is_empty());
        assert!(OPEN_CUSTOM.lock().expect("lock").is_none());
        assert_eq!(
            turnip_loader::global_driver_manager()
                .read()
                .expect("manager")
                .active_driver_id(),
            None
        );
        assert_eq!(
            turnip_loader::DriverManager::load_from_root(&root).active_driver_id(),
            None,
            "the rollback is persisted"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn a_driver_library_changed_after_its_check_is_dropped_before_probing() {
        let _serial = RT_TEST_LOCK.lock().expect("test lock");
        init_rt("restat", 0);
        let library = std::env::temp_dir().join(format!("xf7_rt_restat_{}.so", std::process::id()));
        std::fs::write(&library, b"\x7fELF one").expect("library");
        let stamp = file_stamp(&library).expect("stamp");
        let sentinel = 0x7000_0000usize;
        *OPEN_CUSTOM.lock().expect("lock") = Some(("t".to_owned(), sentinel));
        *OPEN_CUSTOM_LIBRARY.lock().expect("lock") = Some((library.clone(), stamp));
        host::seam::reset();
        host::seam::script("probe_vulkan", XeStatus::Ok as i32);
        host::seam::script_probe(&driver_info(
            VK_DRIVER_ID_MESA_TURNIP,
            "turnip Mesa driver",
            "Mesa",
        ));
        let mut buf = [0u8; 2048];
        let mut len = 0usize;

        assert_eq!(
            xe_rt_probe_vulkan_driver(buf.as_mut_ptr(), buf.len(), &raw mut len),
            XeStatus::Ok as i32
        );
        assert_eq!(host::seam::take_calls(), ["probe_vulkan"]);
        assert!(OPEN_CUSTOM.lock().expect("lock").is_some());
        let changed = "driver t did not load: its library changed on disk after it was checked";
        let dropped = || {
            OPEN_CUSTOM.lock().expect("lock").is_none()
                && OPEN_CUSTOM_LIBRARY.lock().expect("lock").is_none()
        };

        // Changed before the probe: nothing is probed.
        std::fs::write(&library, b"\x7fELF two, longer").expect("replace");
        assert_eq!(
            xe_rt_probe_vulkan_driver(buf.as_mut_ptr(), buf.len(), &raw mut len),
            XeStatus::DriverLoadFailed as i32
        );
        assert_eq!(len, 0);
        assert!(host::seam::take_calls().is_empty(), "nothing was probed");
        assert_eq!(last_error_text(), changed);
        assert!(dropped());

        // Changed while the probe ran: its result is discarded.
        let stamp = file_stamp(&library).expect("stamp");
        *OPEN_CUSTOM.lock().expect("lock") = Some(("t".to_owned(), sentinel));
        *OPEN_CUSTOM_LIBRARY.lock().expect("lock") = Some((library.clone(), stamp));
        let swapped = library.clone();
        host::seam::during_next_probe(move || {
            std::fs::write(&swapped, b"\x7fELF three, longer still").expect("swap");
        });
        assert_eq!(
            xe_rt_probe_vulkan_driver(buf.as_mut_ptr(), buf.len(), &raw mut len),
            XeStatus::DriverLoadFailed as i32
        );
        assert_eq!(len, 0);
        assert_eq!(host::seam::take_calls(), ["probe_vulkan"]);
        assert_eq!(last_error_text(), changed);
        assert!(dropped());

        // No recorded stamp: fails closed.
        *OPEN_CUSTOM.lock().expect("lock") = Some(("t".to_owned(), sentinel));
        assert_eq!(
            xe_rt_probe_vulkan_driver(buf.as_mut_ptr(), buf.len(), &raw mut len),
            XeStatus::DriverLoadFailed as i32
        );
        assert!(host::seam::take_calls().is_empty(), "nothing was probed");
        assert_eq!(last_error_text(), changed);
        assert!(dropped());
        host::seam::reset();
        let _ = std::fs::remove_file(&library);
        assert_eq!(xe_rt_shutdown(), XeStatus::Ok as i32);
    }

    #[cfg(unix)]
    #[test]
    fn only_the_pinned_entry_point_imports_as_pinned() {
        use std::os::fd::IntoRawFd as _;
        let _serial = RT_TEST_LOCK.lock().expect("test lock");
        let path = std::env::temp_dir().join(format!("xf7_rt_pin_{}.zip", std::process::id()));
        std::fs::write(&path, b"not-a-zip").expect("write");
        let root = std::env::temp_dir().join(format!("xf7_rt_pin_root_{}", std::process::id()));
        let root = root.to_str().expect("utf8").to_owned();
        let mut buf = [0u8; 512];
        let mut len = 0usize;
        let mut digest = String::new();
        let import = |pinned: Option<u8>, digest: &str, len: &mut usize, buf: &mut [u8]| {
            let fd = File::open(&path).expect("open").into_raw_fd();
            let sha = b"".as_ptr();
            match pinned {
                Some(p) => xe_driver_import_zip_fd_pinned(
                    fd,
                    digest.as_ptr(),
                    digest.len(),
                    root.as_ptr(),
                    root.len(),
                    p,
                    buf.as_mut_ptr(),
                    buf.len(),
                    len,
                ),
                None => xe_driver_import_zip_fd(
                    fd,
                    sha,
                    0,
                    root.as_ptr(),
                    root.len(),
                    buf.as_mut_ptr(),
                    buf.len(),
                    len,
                ),
            }
        };
        let unsafe_zip = turnip_loader::DriverError::ZipUnsafe.to_status_code();
        assert_eq!(import(None, &digest, &mut len, &mut buf), unsafe_zip);
        assert_eq!(import(Some(0), &digest, &mut len, &mut buf), unsafe_zip);
        assert_eq!(
            import(Some(1), &digest, &mut len, &mut buf),
            XeStatus::DriverShaMismatch as i32
        );
        assert_eq!(
            last_error_text(),
            "a pinned package needs its manifest SHA-256"
        );
        // A matching digest is not enough when the APK's manifest does not pin it.
        digest = turnip_loader::sha256_hex(b"not-a-zip");
        assert_eq!(
            import(Some(1), &digest, &mut len, &mut buf),
            XeStatus::DriverShaMismatch as i32
        );
        assert_eq!(
            last_error_text(),
            "the package is not one this app's driver manifest pins"
        );
        let _ = std::fs::remove_file(&path);
    }

    fn scratch_dirs(tag: &str) -> (String, String) {
        let base = std::env::temp_dir().join(format!("xf7_rt_{tag}_{}", std::process::id()));
        let app = base.join("files");
        let cache = base.join("cache");
        (
            app.to_str().expect("utf8").to_owned(),
            cache.to_str().expect("utf8").to_owned(),
        )
    }

    fn init_rt(tag: &str, sysmem: u8) -> (String, String) {
        let (app, cache) = scratch_dirs(tag);
        let drv = b"Turnip A8xx";
        assert_eq!(
            xe_rt_init(
                app.as_ptr(),
                app.len(),
                cache.as_ptr(),
                cache.len(),
                drv.as_ptr(),
                drv.len(),
                sysmem
            ),
            XeStatus::Ok as i32
        );
        (app, cache)
    }

    fn launch(key: &str, toml: &str) -> i32 {
        xe_rt_launch_title(key.as_ptr(), key.len(), toml.as_ptr(), toml.len())
    }

    fn last_error_text() -> String {
        let mut buf = [0u8; 256];
        let n = xe_rt_last_error(buf.as_mut_ptr(), buf.len());
        assert!(n < buf.len());
        assert_eq!(buf[n], 0);
        String::from_utf8(buf[..n].to_vec()).expect("ascii")
    }

    #[test]
    fn hello_and_lifecycle_and_batched_frame_export() {
        let _serial = RT_TEST_LOCK.lock().expect("test lock");
        // SAFETY: xe_hello_from_rust returns a static NUL-terminated UTF-8 string.
        let s = unsafe { CStr::from_ptr(xe_hello_from_rust()) }
            .to_str()
            .expect("utf8");
        assert!(s.contains("hello_from_rust"));

        let (app, cache) = init_rt("lifecycle", 0);
        assert!(Path::new(&app).join("xenia").is_dir());
        assert!(Path::new(&cache).join("xenia").is_dir());

        let update = XeSurfaceUpdate {
            native_window_ptr: 0xDEAD_BEEF,
            width_px: 2184,
            height_px: 1968,
            posture: FoldPosture::UnfoldedFlat as u8,
            flex_split_enabled: 0,
            _pad: [0; 2],
        };
        assert_eq!(xe_rt_update_surface(&raw const update), XeStatus::Ok as i32);

        let metrics = XeFrameMetrics {
            frame_index: 1,
            frame_time_ns: 33_333_000,
            cpu_work_ns: 10_000_000,
            gpu_work_ns: 16_000_000,
            draw_calls: 120,
            gmem_loads: 2,
            gmem_stores: 2,
            fbo_switches: 4,
            shader_compile_stalls: 0,
            pipeline_cache_hits: 0,
            pipeline_cache_lookups: 0,
            jit_cache_used_bytes: 16 * 1024 * 1024,
            jit_cache_cap_bytes: 256 * 1024 * 1024,
        };
        let mut target = XeFramePacingTarget::default();
        assert_eq!(
            xe_rt_on_frame_presented(&raw const metrics, &raw mut target),
            XeStatus::Ok as i32
        );
        assert_eq!(target.target_fps, 60);

        let mut zip_path = std::env::temp_dir();
        zip_path.push(format!("xf7_diag_{}.zip", std::process::id()));
        let path_str = zip_path.to_str().expect("utf8 path");
        assert_eq!(
            xe_rt_export_diagnostic_zip(path_str.as_ptr(), path_str.len()),
            XeStatus::Ok as i32
        );
        let bytes = std::fs::read(&zip_path).expect("zip written");
        assert_eq!(&bytes[0..4], b"PK\x03\x04");
        let _ = std::fs::remove_file(&zip_path);

        assert_eq!(xe_rt_shutdown(), XeStatus::Ok as i32);
    }

    #[test]
    fn launch_key_resolution() {
        let none = |_: &str| None;
        assert_eq!(
            resolve_launch_path("/data/x.xex", none),
            Ok("/data/x.xex".to_owned())
        );
        assert_eq!(
            resolve_launch_path("content://doc/1", |k| (k == "content://doc/1")
                .then_some(42)),
            Ok("/proc/self/fd/42".to_owned())
        );
        assert!(resolve_launch_path("content://unknown", none).is_err());
        assert!(resolve_launch_path("", none).is_err());
        assert!(resolve_launch_path("a\0b", |_| Some(3)).is_err());
        assert!(resolve_launch_path("/a\0b", none).is_err());
    }

    #[test]
    fn failed_driver_open_always_leaves_a_driver_reason() {
        let _serial = RT_TEST_LOCK.lock().expect("test lock");
        clear_last_error();
        let id = "no-such-driver";
        let mut handle: *mut c_void = core::ptr::null_mut();
        let rc = xe_turnip_open_vulkan(
            id.as_ptr(),
            id.len(),
            core::ptr::null(),
            0,
            0,
            &raw mut handle,
        );
        assert_ne!(rc, XeStatus::Ok as i32);
        assert!(handle.is_null());
        assert!(
            last_error_text().contains("driver"),
            "{}",
            last_error_text()
        );
    }

    #[test]
    fn init_loads_an_installed_driver_before_it_is_opened() {
        let _serial = RT_TEST_LOCK.lock().expect("test lock");
        if rt_slot().read().expect("lock").is_some() {
            assert_eq!(xe_rt_shutdown(), XeStatus::Ok as i32);
        }
        *turnip_loader::global_driver_manager()
            .write()
            .expect("manager") = turnip_loader::DriverManager::new();

        let (app, cache) = scratch_dirs("registry_load");
        let drivers = Path::new(&app).join("drivers");
        let library = drivers.join("installed").join("vulkan.ad08xx.so");
        std::fs::create_dir_all(library.parent().expect("dir")).expect("mkdir");
        std::fs::write(&library, b"\x7fELF").expect("library");
        std::fs::write(
            drivers.join(".driver-registry.json"),
            "{\n  \"active_driver_id\": \"installed\",\n  \"last_known_good_id\": \"\",\n  \"drivers\": [\n    {\"driver_id\":\"installed\",\"display_name\":\"installed\",\"sha256\":\"\",\"mesa_commit\":\"\",\"library\":\"vulkan.ad08xx.so\",\"library_sha256\":\"\",\"status\":\"unverified\",\"bundled\":false}\n  ]\n}\n",
        )
        .expect("registry");

        let drv = b"";
        assert_eq!(
            xe_rt_init(
                app.as_ptr(),
                app.len(),
                cache.as_ptr(),
                cache.len(),
                drv.as_ptr(),
                drv.len(),
                0
            ),
            XeStatus::Ok as i32
        );

        let mut buf = [0u8; 2048];
        let mut len = 0usize;
        assert_eq!(
            xe_driver_list(buf.as_mut_ptr(), buf.len(), &raw mut len),
            XeStatus::Ok as i32
        );
        let listed = String::from_utf8(buf[..len].to_vec()).expect("json");
        assert!(listed.contains("\"driver_id\":\"installed\""), "{listed}");

        let id = "installed";
        let mut handle: *mut c_void = core::ptr::null_mut();
        let rc = xe_turnip_open_vulkan(
            id.as_ptr(),
            id.len(),
            core::ptr::null(),
            0,
            0,
            &raw mut handle,
        );
        assert_ne!(rc, XeStatus::Ok as i32);
        assert!(handle.is_null());
        let reason = last_error_text();
        assert!(
            !reason.contains("is not installed"),
            "installed driver was not loaded from disk: {reason}"
        );
        assert!(reason.contains("imported by an older version"), "{reason}");

        assert_eq!(xe_rt_shutdown(), XeStatus::Ok as i32);
        let _ = std::fs::remove_dir_all(Path::new(&app).parent().expect("base"));
    }

    #[test]
    fn launch_forwards_to_host_and_records_title_only_on_success() {
        let _serial = RT_TEST_LOCK.lock().expect("test lock");
        assert_eq!(launch("/x.xex", ""), XeStatus::NotInitialized as i32);
        init_rt("launch", 0);

        assert_eq!(launch("", ""), XeStatus::InvalidArg as i32);
        assert!(last_error_text().contains("empty"));
        assert_eq!(launch("content://nope", ""), XeStatus::InvalidArg as i32);
        assert!(last_error_text().contains("registered"));
        assert_eq!(launch("a\0b", ""), XeStatus::InvalidArg as i32);
        assert!(last_error_text().contains("NUL"));
        assert_eq!(launch("/x.xex", "a = \"b\0\""), XeStatus::InvalidArg as i32);

        // No core is linked on the test host: the host reports it and nothing is recorded.
        assert_eq!(launch("/x.xex", "a = 1"), XeStatus::CoreNotLinked as i32);
        assert_eq!(
            last_error_text(),
            "the Xenia core is not linked into this build"
        );
        let active = rt_slot()
            .read()
            .expect("lock")
            .as_ref()
            .expect("init")
            .active_title_uri
            .clone();
        assert_eq!(active, None);

        assert_eq!(xe_rt_set_paused(1), XeStatus::CoreNotLinked as i32);
        assert_eq!(xe_rt_core_status(), 0);
        assert_eq!(xe_rt_stop_title(), XeStatus::Ok as i32);
        assert_eq!(xe_rt_shutdown(), XeStatus::Ok as i32);
    }

    #[cfg(unix)]
    #[test]
    fn saf_key_resolves_to_proc_fd_and_stays_registered() {
        use std::os::fd::IntoRawFd as _;
        let path = std::env::temp_dir().join(format!("xf7_rt_saf_{}.bin", std::process::id()));
        std::fs::write(&path, b"synthetic").expect("write");
        let fd = File::open(&path).expect("open").into_raw_fd();
        let _ = std::fs::remove_file(&path);
        let key = format!("content://xf7.test/{fd}");
        assert_eq!(saf_vfs::saf_register_fd(&key, fd, 9), XeStatus::Ok as i32);
        let resolved = resolve_launch_path(&key, |k| saf_vfs::global_registry().raw_fd(k));
        assert_eq!(resolved, Ok(format!("/proc/self/fd/{fd}")));
        assert!(saf_vfs::global_registry().resolve_handle(&key).is_some());
        assert_eq!(saf_vfs::saf_unregister_fd(&key), XeStatus::Ok as i32);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn launch_fd_duplicate_outlives_registry_entry() {
        use std::os::fd::IntoRawFd as _;
        let path = std::env::temp_dir().join(format!("xf7_rt_dup_{}.bin", std::process::id()));
        std::fs::write(&path, b"synthetic").expect("write");
        let fd = File::open(&path).expect("open").into_raw_fd();
        let _ = std::fs::remove_file(&path);
        let key = format!("content://xf7.test/dup/{fd}");
        assert_eq!(saf_vfs::saf_register_fd(&key, fd, 9), XeStatus::Ok as i32);
        assert!(dup_registered_fd("/direct/path.xex").is_none());
        assert!(dup_registered_fd("content://xf7.test/unknown").is_none());

        let dup = dup_registered_fd(&key).expect("duplicate");
        assert_ne!(dup.as_raw_fd(), fd);
        // The registry closes the original; the duplicate keeps the file readable.
        assert_eq!(saf_vfs::saf_unregister_fd(&key), XeStatus::Ok as i32);
        let proc_path = format!("/proc/self/fd/{}", dup.as_raw_fd());
        assert_eq!(std::fs::read(proc_path).expect("read dup"), b"synthetic");
    }

    #[test]
    fn surface_update_maps_core_not_linked_to_ok() {
        let _serial = RT_TEST_LOCK.lock().expect("test lock");
        init_rt("surface", 0);
        let update = XeSurfaceUpdate {
            native_window_ptr: 0,
            width_px: 2520,
            height_px: 1080,
            posture: 0,
            flex_split_enabled: 0,
            _pad: [0; 2],
        };
        assert_eq!(xe_rt_update_surface(&raw const update), XeStatus::Ok as i32);
        assert_eq!(xe_rt_shutdown(), XeStatus::Ok as i32);
    }

    #[test]
    fn last_error_is_ascii_nul_terminated_and_reports_full_length() {
        let _serial = RT_TEST_LOCK.lock().expect("test lock");
        let mut out = [0xFFu8; 8];
        assert_eq!(copy_ascii_message("caf\u{e9} ok\n", &mut out), 9);
        assert_eq!(&out, b"caf?? o\0");
        let mut one = [0xFFu8; 1];
        assert_eq!(copy_ascii_message("abc", &mut one), 3);
        assert_eq!(one, [0]);
        let mut roomy = [0xFFu8; 8];
        assert_eq!(copy_ascii_message("abc", &mut roomy), 3);
        assert_eq!(&roomy[..4], b"abc\0");
        assert_eq!(copy_ascii_message("abc", &mut []), 3);
        assert_eq!(
            xe_rt_last_error(core::ptr::null_mut(), 0),
            last_error_text_len()
        );
    }

    fn last_error_text_len() -> usize {
        LAST_ERROR.lock().map(|g| g.len()).unwrap_or_default()
    }

    #[test]
    fn tu_debug_sysmem_is_merged_into_existing_value() {
        assert_eq!(tu_debug_with_sysmem(None), "sysmem,nobin");
        assert_eq!(tu_debug_with_sysmem(Some("")), "sysmem,nobin");
        assert_eq!(tu_debug_with_sysmem(Some("noubwc")), "noubwc,sysmem,nobin");
        assert_eq!(
            tu_debug_with_sysmem(Some("noubwc,sysmem")),
            "noubwc,sysmem,nobin"
        );
        assert_eq!(
            tu_debug_with_sysmem(Some("noubwc,sysmem,nobin")),
            "noubwc,sysmem,nobin"
        );
    }

    #[test]
    fn flush_pgo_profile_validates_path_length_and_contents() {
        let too_long = vec![b'a'; PATH_MAX_BYTES];
        assert_eq!(
            xe_rt_flush_pgo_profile(too_long.as_ptr(), too_long.len()),
            XeStatus::InvalidArg as i32
        );
        assert_eq!(
            xe_rt_flush_pgo_profile(core::ptr::null(), usize::MAX),
            XeStatus::InvalidArg as i32
        );
        assert_eq!(
            xe_rt_flush_pgo_profile(core::ptr::null(), 0),
            XeStatus::InvalidArg as i32
        );
        assert_eq!(
            xe_rt_flush_pgo_profile(b"a\0b".as_ptr(), 3),
            XeStatus::InvalidArg as i32
        );
        let longest = vec![b'a'; PATH_MAX_BYTES - 1];
        assert_eq!(
            xe_rt_flush_pgo_profile(longest.as_ptr(), longest.len()),
            XeStatus::Ok as i32
        );
    }

    #[test]
    fn init_exports_tu_debug_only_when_requested_and_no_other_driver_variable() {
        let _serial = RT_TEST_LOCK.lock().expect("test lock");
        let fd_dev_before = std::env::var_os("FD_DEV_FEATURES");

        init_rt("tu_debug_on", 1);
        let tu_debug = std::env::var("TU_DEBUG").expect("TU_DEBUG set by xe_rt_init");
        let flags: Vec<&str> = tu_debug.split(',').collect();
        assert!(
            flags.contains(&"sysmem") && flags.contains(&"nobin"),
            "{tu_debug}"
        );
        assert_eq!(std::env::var_os("FD_DEV_FEATURES"), fd_dev_before);
        assert_eq!(xe_rt_shutdown(), XeStatus::Ok as i32);

        init_rt("tu_debug_off", 0);
        assert_eq!(std::env::var_os("FD_DEV_FEATURES"), fd_dev_before);
        assert_eq!(xe_rt_shutdown(), XeStatus::Ok as i32);
    }

    #[test]
    fn injected_handle_is_the_open_custom_driver_handle() {
        let _serial = RT_TEST_LOCK.lock().expect("test lock");
        let sentinel = 0xABCD_0000usize;
        CUSTOM_VK_HANDLE.store(sentinel, Ordering::Release);
        let injected = xe_vulkan_get_injected_handle();
        CUSTOM_VK_HANDLE.store(0, Ordering::Release);
        let handed_out = HANDLE_HANDED_OUT.swap(false, Ordering::AcqRel);
        assert_eq!(injected as usize, sentinel);
        assert!(handed_out);
    }

    fn open_vulkan(id: &str) -> (i32, *mut c_void) {
        let mut handle: *mut c_void = core::ptr::null_mut();
        let rc = xe_turnip_open_vulkan(
            id.as_ptr(),
            id.len(),
            core::ptr::null(),
            0,
            0,
            &raw mut handle,
        );
        (rc, handle)
    }

    #[test]
    fn open_gate_allows_one_loader_per_process() {
        assert_eq!(open_gate(false, None, "a"), OpenGate::Load);
        assert_eq!(open_gate(true, None, "a"), OpenGate::Refuse);
        assert_eq!(open_gate(false, Some(("a", 7)), "a"), OpenGate::Reuse(7));
        assert_eq!(open_gate(true, Some(("a", 7)), "a"), OpenGate::Reuse(7));
        assert_eq!(open_gate(false, Some(("a", 7)), "b"), OpenGate::Refuse);
    }

    #[test]
    fn open_after_a_loader_was_handed_out_is_refused_and_the_same_driver_is_reused() {
        let _serial = RT_TEST_LOCK.lock().expect("test lock");
        HANDLE_HANDED_OUT.store(true, Ordering::Release);
        let (rc, handle) = open_vulkan("turnip-x");
        assert_eq!(rc, XeStatus::AlreadyInitialized as i32);
        assert!(handle.is_null());
        assert_eq!(last_error_text(), LOADER_IN_USE_REASON);

        let sentinel = 0x5150_0000usize;
        *OPEN_CUSTOM.lock().expect("lock") = Some(("turnip-x".to_owned(), sentinel));
        let (rc, handle) = open_vulkan("turnip-x");
        assert_eq!(rc, XeStatus::Ok as i32);
        assert_eq!(handle as usize, sentinel);
        assert_eq!(open_vulkan("other").0, XeStatus::AlreadyInitialized as i32);

        *OPEN_CUSTOM.lock().expect("lock") = None;
        HANDLE_HANDED_OUT.store(false, Ordering::Release);
    }

    fn driver_info(id: u32, name: &str, detail: &str) -> host::XeVulkanDriverInfo {
        let mut info = host::XeVulkanDriverInfo {
            driver_id: id,
            driver_version: 7,
            api_version: 4_206_592,
            vendor_id: 0x5143,
            device_id: 0x4402,
            custom_loader: 1,
            ..host::XeVulkanDriverInfo::default()
        };
        info.driver_name[..name.len()].copy_from_slice(name.as_bytes());
        info.driver_info[..detail.len()].copy_from_slice(detail.as_bytes());
        info.device_name[..9].copy_from_slice(b"Adreno \"8");
        info
    }

    #[test]
    fn probe_json_has_the_contract_fields_in_order() {
        let info = driver_info(18, "turnip Mesa driver", "Mesa 26.0.0");
        assert_eq!(
            probe_json(&info, Some("turnip-a8xx-pinned")),
            "{\"driver_id\":18,\"driver_name\":\"turnip Mesa driver\",\"driver_info\":\"Mesa 26.0.0\",\"driver_version\":7,\"api_version\":4206592,\"vendor_id\":20803,\"device_id\":17410,\"device_name\":\"Adreno \\\"8\",\"custom_loader\":true,\"custom_requested\":\"turnip-a8xx-pinned\",\"matches\":true}"
        );
        let system = host::XeVulkanDriverInfo {
            custom_loader: 0,
            ..driver_info(8, "Qualcomm", "")
        };
        let json = probe_json(&system, None);
        assert!(
            json.ends_with("\"custom_loader\":false,\"custom_requested\":null,\"matches\":true}")
        );
    }

    #[test]
    fn a_custom_driver_that_is_not_turnip_is_dropped() {
        let ok = XeStatus::Ok as i32;
        let failed = XeStatus::DriverLoadFailed as i32;
        let qualcomm = driver_info(8, "Qualcomm Technologies Inc. Adreno Vulkan Driver", "x");
        let out = probe_outcome(ok, &qualcomm, Some("turnip-x"), "");
        assert_eq!(out.status, failed);
        assert!(out.drop_custom);
        assert!(out
            .json
            .as_deref()
            .is_some_and(|j| j.contains("\"matches\":false")));
        assert_eq!(
            out.reason.as_deref(),
            Some("driver turnip-x did not load: the Vulkan driver in use is \"Qualcomm Technologies Inc. Adreno Vulkan Driver\" (driverID 8), not Turnip")
        );

        let turnip = driver_info(18, "turnip Mesa driver", "Mesa");
        let out = probe_outcome(ok, &turnip, Some("turnip-x"), "");
        assert_eq!((out.status, out.drop_custom, out.reason), (ok, false, None));
        let out = probe_outcome(ok, &qualcomm, None, "");
        assert_eq!((out.status, out.drop_custom), (ok, false));
    }

    #[test]
    fn a_failed_probe_names_the_cause_and_drops_only_a_custom_driver() {
        let failed = XeStatus::DriverLoadFailed as i32;
        let none = host::XeVulkanDriverInfo::default();
        let out = probe_outcome(failed, &none, Some("t"), "no Vulkan physical device");
        assert_eq!(out.status, failed);
        assert!(out.drop_custom);
        assert_eq!(out.json, None);
        assert_eq!(
            out.reason.as_deref(),
            Some("driver t did not load: no Vulkan device found")
        );
        let out = probe_outcome(
            failed,
            &none,
            Some("t"),
            "vkCreateInstance returned VK_ERROR_INCOMPATIBLE_DRIVER",
        );
        assert_eq!(
            out.reason.as_deref(),
            Some("driver t did not load: vkCreateInstance returned VK_ERROR_INCOMPATIBLE_DRIVER")
        );
        let out = probe_outcome(failed, &none, None, "");
        assert_eq!(out.status, failed);
        assert!(!out.drop_custom);

        for rc in [XeStatus::AlreadyInitialized, XeStatus::CoreNotLinked] {
            let out = probe_outcome(rc as i32, &none, Some("t"), "");
            assert_eq!(out.status, rc as i32);
            assert!(!out.drop_custom);
            assert!(out.reason.is_some());
        }
    }

    #[test]
    fn probe_and_fps_floor_need_an_initialized_runtime() {
        let _serial = RT_TEST_LOCK.lock().expect("test lock");
        let mut buf = [0u8; 64];
        let mut len = 99usize;
        assert_eq!(
            xe_rt_probe_vulkan_driver(buf.as_mut_ptr(), buf.len(), core::ptr::null_mut()),
            XeStatus::InvalidArg as i32
        );
        assert_eq!(
            xe_rt_probe_vulkan_driver(buf.as_mut_ptr(), buf.len(), &raw mut len),
            XeStatus::NotInitialized as i32
        );
        assert_eq!(xe_rt_set_fps_floor(30), XeStatus::NotInitialized as i32);

        init_rt("probe", 0);
        let sentinel = 0x7000_0000usize;
        let library = std::env::temp_dir().join(format!("xf7_rt_probe_{}.so", std::process::id()));
        std::fs::write(&library, b"\x7fELF").expect("library");
        let stamp = file_stamp(&library).expect("stamp");
        *OPEN_CUSTOM.lock().expect("lock") = Some(("t".to_owned(), sentinel));
        *OPEN_CUSTOM_LIBRARY.lock().expect("lock") = Some((library.clone(), stamp));
        assert_eq!(
            xe_rt_probe_vulkan_driver(buf.as_mut_ptr(), buf.len(), &raw mut len),
            XeStatus::CoreNotLinked as i32
        );
        assert_eq!(len, 0);
        // Nothing was probed, so the custom driver stays.
        assert!(OPEN_CUSTOM.lock().expect("lock").is_some());
        *OPEN_CUSTOM.lock().expect("lock") = None;
        *OPEN_CUSTOM_LIBRARY.lock().expect("lock") = None;
        let _ = std::fs::remove_file(&library);

        assert_eq!(xe_rt_set_fps_floor(25), XeStatus::InvalidArg as i32);
        assert!(last_error_text().contains("25"));
        assert_eq!(GLOBAL_ADPF.fps_floor(), 0);
        assert_eq!(xe_rt_set_fps_floor(30), XeStatus::Ok as i32);
        assert_eq!(GLOBAL_ADPF.fps_floor(), 30);
        assert_eq!(xe_adpf_init(60, 0), XeStatus::Ok as i32);
        assert_eq!(GLOBAL_ADPF.fps_floor(), 30);
        assert_eq!(xe_rt_set_fps_floor(0), XeStatus::Ok as i32);
        assert_eq!(xe_rt_shutdown(), XeStatus::Ok as i32);
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn guest_dialog_input_is_forwarded_to_the_host() {
        let _serial = RT_TEST_LOCK.lock().expect("test lock");
        host::seam::reset();
        assert_eq!(
            xe_rt_ui_touch(0, 0, 10.0, 20.0),
            XeStatus::NotInitialized as i32
        );

        init_rt("ui", 0);
        let _ = host::seam::take_calls();
        assert_eq!(xe_rt_ui_touch(1, 4, 0.0, 0.0), XeStatus::InvalidArg as i32);
        assert_eq!(xe_rt_ui_key(0, 1), XeStatus::InvalidArg as i32);
        assert_eq!(xe_rt_ui_char(0), XeStatus::InvalidArg as i32);
        let mut wants = 9u8;
        assert_eq!(
            xe_rt_ui_wants_text(&raw mut wants),
            XeStatus::CoreNotLinked as i32
        );
        assert_eq!(wants, 0);

        host::seam::script("ui_touch", XeStatus::Ok as i32);
        host::seam::script("ui_key", XeStatus::Ok as i32);
        host::seam::script("ui_char", XeStatus::Ok as i32);
        assert_eq!(xe_rt_ui_touch(2, 0, 4.0, 8.0), XeStatus::Ok as i32);
        assert_eq!(xe_rt_ui_key(0x08, 1), XeStatus::Ok as i32);
        assert_eq!(xe_rt_ui_char(u16::from(b'A')), XeStatus::Ok as i32);
        assert_eq!(
            host::seam::take_calls(),
            [
                "ui_wants_text",
                "ui_touch(0)",
                "ui_key(65544)",
                "ui_char(65)"
            ]
        );
        host::seam::reset();
        assert_eq!(xe_rt_shutdown(), XeStatus::Ok as i32);
    }

    #[test]
    fn frame_timestamps_follow_the_monotonic_clock() {
        let _serial = RT_TEST_LOCK.lock().expect("test lock");
        init_rt("clock", 0);
        let metrics = XeFrameMetrics {
            frame_index: 7,
            frame_time_ns: 33_333_333,
            cpu_work_ns: 33_333_333,
            ..XeFrameMetrics::default()
        };
        let mut target = XeFramePacingTarget::default();
        assert_eq!(
            xe_rt_on_frame_presented(&raw const metrics, &raw mut target),
            0
        );
        let first = telemetry_ring::global_ring()
            .latest_slot()
            .expect("slot")
            .timestamp_ns;
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert_eq!(
            xe_rt_on_frame_presented(&raw const metrics, &raw mut target),
            0
        );
        let second = telemetry_ring::global_ring()
            .latest_slot()
            .expect("slot")
            .timestamp_ns;
        // Real elapsed time (>= 30 ms), not the 33 ms the frame time would add.
        assert!(second > first);
        assert!(second - first >= 30_000_000);
        assert!(second - first < 10_000_000_000);
        assert_eq!(xe_rt_shutdown(), XeStatus::Ok as i32);
    }

    #[test]
    fn input_connection_ffi() {
        let _serial = RT_TEST_LOCK.lock().expect("test lock");
        assert_eq!(xe_input_set_connected(4, 1), XeStatus::InvalidArg as i32);
        assert_eq!(xe_input_push_key(3, 96, 1), XeStatus::Ok as i32);
        assert_ne!(xe_input_connected_mask() & 0b1000, 0);
        assert_eq!(xe_input_set_connected(3, 0), XeStatus::Ok as i32);
        assert_eq!(xe_input_connected_mask() & 0b1000, 0);
        let mut st = XeGamepadState::default();
        assert_eq!(xe_input_poll_state(3, &raw mut st), XeStatus::Ok as i32);
        assert_eq!(st, XeGamepadState::default());
        assert_eq!(xe_input_set_connected(3, 1), XeStatus::Ok as i32);
        assert_ne!(xe_input_connected_mask() & 0b1000, 0);
        assert_eq!(xe_input_set_connected(3, 0), XeStatus::Ok as i32);
    }

    #[test]
    fn input_ffi_roundtrip() {
        let _serial = RT_TEST_LOCK.lock().expect("test lock");
        assert_eq!(xe_input_push_key(0, 96, 1), XeStatus::Ok as i32);
        let mut st = XeGamepadState::default();
        assert_eq!(xe_input_poll_state(0, &raw mut st), XeStatus::Ok as i32);
        assert_ne!(st.buttons_mask & input_mapper::XINPUT_A, 0);
    }

    #[test]
    fn xe_reader_open_rejects_oversized_prefetch_bytes() {
        let mut handle = 0usize;
        let rc = xe_reader_open(1, xex_iso_reader::MAX_PREFETCH_BYTES + 1, &raw mut handle);
        assert_eq!(rc, XeStatus::InvalidArg as i32);
    }

    #[cfg(unix)]
    #[test]
    fn xe_driver_import_zip_fd_closes_fd_on_early_error() {
        use std::os::fd::IntoRawFd as _;
        extern "C" {
            fn fcntl(fd: core::ffi::c_int, cmd: core::ffi::c_int, ...) -> core::ffi::c_int;
        }
        const F_GETFD: core::ffi::c_int = 1;

        let path = std::env::temp_dir().join("xf7-rt-fd-leak-test.bin");
        std::fs::write(&path, b"not-a-zip").expect("write temp");
        let raw_fd = File::open(&path).expect("open temp").into_raw_fd();
        let _ = std::fs::remove_file(&path);

        // Pass null out_len -> early InvalidArg return; FD MUST still be closed!
        let rc = xe_driver_import_zip_fd(
            raw_fd,
            core::ptr::null(),
            0,
            core::ptr::null(),
            0,
            core::ptr::null_mut(),
            0,
            core::ptr::null_mut(),
        );
        assert_eq!(rc, XeStatus::InvalidArg as i32);
        // SAFETY: fcntl(F_GETFD) on closed fd returns -1 (EBADF).
        let check = unsafe { fcntl(raw_fd, F_GETFD) };
        assert_eq!(check, -1);
    }
}
