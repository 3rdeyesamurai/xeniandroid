#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use core::ffi::{c_char, c_void};
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock, RwLock};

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

#[derive(Debug, Clone)]
struct RuntimeState {
    _app_private_dir: String,
    _cache_dir: String,
    _active_driver_id: String,
    _tu_debug_sysmem: bool,
    active_title_uri: Option<String>,
    surface_window_ptr: usize,
    surface_width: u32,
    surface_height: u32,
    posture: FoldPosture,
    flex_split_enabled: bool,
}

static RUNTIME_STATE: OnceLock<RwLock<Option<RuntimeState>>> = OnceLock::new();
static GLOBAL_ADPF: AdpfGovernor = AdpfGovernor::new(30, false);
static ADPF_INITIALIZED: AtomicBool = AtomicBool::new(false);
static GLOBAL_INPUT: InputMapper = InputMapper::new();
static FRAME_CLOCK_NS: AtomicU64 = AtomicU64::new(0);

fn rt_slot() -> &'static RwLock<Option<RuntimeState>> {
    RUNTIME_STATE.get_or_init(|| RwLock::new(None))
}

static HELLO_MSG: &[u8] = b"hello_from_rust: xenia-android-runtime (M1)\0";

/// M0/M1 smoke-check FFI export.
#[no_mangle]
pub extern "C" fn xe_hello_from_rust() -> *const c_char {
    HELLO_MSG.as_ptr().cast::<c_char>()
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

    let Ok(mut guard) = rt_slot().write() else {
        return XeStatus::InternalError as i32;
    };
    if guard.is_some() {
        return XeStatus::AlreadyInitialized as i32;
    }

    let sysmem = tu_debug_sysmem != 0;
    *guard = Some(RuntimeState {
        _app_private_dir: app_dir.to_owned(),
        _cache_dir: cache_dir.to_owned(),
        _active_driver_id: driver_id.to_owned(),
        _tu_debug_sysmem: sysmem,
        active_title_uri: None,
        surface_window_ptr: 0,
        surface_width: 0,
        surface_height: 0,
        posture: FoldPosture::Cover,
        flex_split_enabled: false,
    });

    let mut meta = SessionMetadata {
        host_page_size_bytes: host_page_size(),
        tu_debug_sysmem: sysmem,
        ..SessionMetadata::default()
    };
    if !driver_id.is_empty() {
        driver_id.clone_into(&mut meta.driver_name);
    }
    telemetry_ring::set_session_metadata(meta);
    GLOBAL_ADPF.configure(30, false);
    ADPF_INITIALIZED.store(true, Ordering::Release);
    XeStatus::Ok as i32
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
    ADPF_INITIALIZED.store(false, Ordering::Release);
    let _ = audio_pipeline::xe_audio_shutdown();
    XeStatus::Ok as i32
}

/// Launches a registered SAF title URI with optional per-game TOML override.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_rt_launch_title(
    uri_key_utf8: *const u8,
    uri_key_len: usize,
    _override_toml_utf8: *const u8,
    _override_toml_len: usize,
) -> i32 {
    let Some(uri_key) = read_utf8_arg(uri_key_utf8, uri_key_len) else {
        return XeStatus::InvalidArg as i32;
    };
    if uri_key.is_empty() {
        return XeStatus::InvalidArg as i32;
    }
    let Ok(mut guard) = rt_slot().write() else {
        return XeStatus::InternalError as i32;
    };
    let Some(state) = guard.as_mut() else {
        return XeStatus::NotInitialized as i32;
    };
    state.active_title_uri = Some(uri_key.to_owned());
    XeStatus::Ok as i32
}

/// Stops the active title cleanly.
#[no_mangle]
pub extern "C" fn xe_rt_stop_title() -> i32 {
    let Ok(mut guard) = rt_slot().write() else {
        return XeStatus::InternalError as i32;
    };
    let Some(state) = guard.as_mut() else {
        return XeStatus::NotInitialized as i32;
    };
    state.active_title_uri = None;
    XeStatus::Ok as i32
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
    XeStatus::Ok as i32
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
    let now_ns = FRAME_CLOCK_NS
        .fetch_add(m.frame_time_ns.max(1), Ordering::Relaxed)
        .saturating_add(m.frame_time_ns.max(1));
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
        audio_underruns_delta: 0,
        io_read_stalls_delta: 0,
        jit_cache_used_kib: (m.jit_cache_used_bytes / 1024).min(u64::from(u32::MAX)) as u32,
        pipeline_cache_hit_permille: 0,
        adpf_target_fps: target.target_fps.min(u32::from(u8::MAX)) as u8,
        flags,
        _reserved: [0; 12],
    };
    let _ = telemetry_ring::global_ring().push(slot);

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
        false,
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
        Err(e) => e.to_status_code(),
    }
}

#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_driver_select(driver_id_utf8: *const u8, driver_id_len: usize) -> i32 {
    let Some(id) = read_utf8_arg(driver_id_utf8, driver_id_len) else {
        return XeStatus::InvalidArg as i32;
    };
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
    let Ok(mut guard) = turnip_loader::global_driver_manager().write() else {
        return XeStatus::InternalError as i32;
    };
    match guard.delete(id) {
        Ok(()) => XeStatus::Ok as i32,
        Err(e) => e.to_status_code(),
    }
}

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
    let Ok(mut guard) = turnip_loader::global_driver_manager().write() else {
        return XeStatus::InternalError as i32;
    };
    match guard.open_with_loader(driver_id, enable_sysmem_fallback != 0, |so_path| {
        turnip_loader::dlopen_turnip_library_with_dir(so_path, native_lib_dir)
    }) {
        Ok(handle) => {
            // SAFETY: out_dlopen_handle was checked non-null.
            unsafe {
                *out_dlopen_handle = handle;
            }
            XeStatus::Ok as i32
        }
        Err(e) => e.to_status_code(),
    }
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

    #[test]
    fn hello_and_lifecycle_and_batched_frame_export() {
        // SAFETY: xe_hello_from_rust returns a static NUL-terminated UTF-8 string.
        let s = unsafe { CStr::from_ptr(xe_hello_from_rust()) }
            .to_str()
            .expect("utf8");
        assert!(s.contains("hello_from_rust"));

        let app = b"/tmp/xenia_app";
        let cache = b"/tmp/xenia_cache";
        let drv = b"Turnip A8xx";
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
            jit_cache_used_bytes: 16 * 1024 * 1024,
            jit_cache_cap_bytes: 256 * 1024 * 1024,
        };
        let mut target = XeFramePacingTarget::default();
        assert_eq!(
            xe_rt_on_frame_presented(&raw const metrics, &raw mut target),
            XeStatus::Ok as i32
        );
        assert_eq!(target.target_fps, 30);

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
    fn input_ffi_roundtrip() {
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
