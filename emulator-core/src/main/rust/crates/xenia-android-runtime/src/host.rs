//! Safe wrappers over the emulator host C ABI declared in `xenia_host.h`.
//!
//! On Android the `xe_host_*` symbols are resolved at link time against the C++ host. On every
//! other target same-named stand-ins report `CORE_NOT_LINKED` so the workspace tests link.
#![cfg_attr(not(target_os = "android"), allow(unused_unsafe))]

use core::ffi::{c_char, c_void};
use std::ffi::CString;

use crate::XeStatus;

/// Mirrors `XeHostStats` in `xenia_host.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::pub_underscore_fields)]
pub struct XeHostStats {
    pub frame_count: u64,
    pub fps_milli: u32,
    pub title_id: u32,
    pub state: u8,
    pub _pad: [u8; 7],
}

/// Length of each string field of `XeVulkanDriverInfo`, NUL included.
pub const DRIVER_INFO_STRING_BYTES: usize = 256;

/// Mirrors `XeVulkanDriverInfo` in `xenia_host.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::pub_underscore_fields)]
pub struct XeVulkanDriverInfo {
    pub driver_id: u32,
    pub driver_version: u32,
    pub api_version: u32,
    pub vendor_id: u32,
    pub device_id: u32,
    pub custom_loader: u8,
    pub _pad: [u8; 3],
    pub driver_name: [u8; DRIVER_INFO_STRING_BYTES],
    pub driver_info: [u8; DRIVER_INFO_STRING_BYTES],
    pub device_name: [u8; DRIVER_INFO_STRING_BYTES],
}

impl Default for XeVulkanDriverInfo {
    fn default() -> Self {
        Self {
            driver_id: 0,
            driver_version: 0,
            api_version: 0,
            vendor_id: 0,
            device_id: 0,
            custom_loader: 0,
            _pad: [0; 3],
            driver_name: [0; DRIVER_INFO_STRING_BYTES],
            driver_info: [0; DRIVER_INFO_STRING_BYTES],
            device_name: [0; DRIVER_INFO_STRING_BYTES],
        }
    }
}

/// Text of a NUL-terminated `XeVulkanDriverInfo` field; invalid UTF-8 is replaced.
pub fn driver_info_text(field: &[u8; DRIVER_INFO_STRING_BYTES]) -> String {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

#[cfg(target_os = "android")]
mod ffi {
    use super::{XeHostStats, XeVulkanDriverInfo};
    use core::ffi::{c_char, c_void};

    extern "C" {
        pub fn xe_host_is_linked() -> i32;
        pub fn xe_host_start(storage_root: *const c_char, cache_root: *const c_char) -> i32;
        pub fn xe_host_set_surface(
            native_window: *mut c_void,
            width_px: u32,
            height_px: u32,
        ) -> i32;
        pub fn xe_host_launch(host_path: *const c_char, config_toml: *const c_char) -> i32;
        pub fn xe_host_set_paused(paused: u8) -> i32;
        pub fn xe_host_stop() -> i32;
        pub fn xe_host_get_stats(out_stats: *mut XeHostStats) -> i32;
        pub fn xe_host_last_error(out_utf8: *mut c_char, cap: usize) -> usize;
        pub fn xe_host_probe_vulkan(out_info: *mut XeVulkanDriverInfo) -> i32;
        pub fn xe_host_save_pipeline_cache(timeout_ms: u32) -> i32;
        pub fn xe_host_ui_touch(pointer_id: u32, action: u8, x: f32, y: f32) -> i32;
        pub fn xe_host_ui_key(virtual_key: u16, down: u8) -> i32;
        pub fn xe_host_ui_char(utf16: u16) -> i32;
        pub fn xe_host_ui_wants_text(out_wants: *mut u8) -> i32;
    }
}

/// Test seam behind the stand-ins: each host call is recorded on the calling thread, and a test
/// may script the status it returns and the driver a probe reports.
#[cfg(all(test, not(target_os = "android")))]
pub mod seam {
    use super::XeVulkanDriverInfo;
    use std::cell::RefCell;

    thread_local! {
        static CALLS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        static STATUS: RefCell<Vec<(&'static str, i32)>> = const { RefCell::new(Vec::new()) };
        static PROBE: RefCell<Option<XeVulkanDriverInfo>> = const { RefCell::new(None) };
        static DURING_PROBE: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    }

    /// Forgets the calls and scripts of this thread.
    pub fn reset() {
        CALLS.with_borrow_mut(Vec::clear);
        STATUS.with_borrow_mut(Vec::clear);
        PROBE.with_borrow_mut(|p| *p = None);
        DURING_PROBE.with_borrow_mut(|d| *d = None);
    }

    /// The calls since the last `take_calls` or `reset`, as `name` or `name(arg)`.
    pub fn take_calls() -> Vec<String> {
        CALLS.with_borrow_mut(std::mem::take)
    }

    /// From now on host call `name` returns `status`.
    pub fn script(name: &'static str, status: i32) {
        STATUS.with_borrow_mut(|s| s.push((name, status)));
    }

    /// From now on a probe reports `info`.
    pub fn script_probe(info: &XeVulkanDriverInfo) {
        PROBE.with_borrow_mut(|p| *p = Some(*info));
    }

    pub(super) fn call(name: &'static str, arg: Option<u32>, status: i32) -> i32 {
        CALLS.with_borrow_mut(|c| {
            c.push(arg.map_or_else(|| name.to_owned(), |a| format!("{name}({a})")));
        });
        STATUS.with_borrow(|s| {
            s.iter()
                .rev()
                .find(|(n, _)| *n == name)
                .map_or(status, |&(_, st)| st)
        })
    }

    /// The next probe runs `action` while it is probing.
    pub fn during_next_probe(action: impl FnOnce() + 'static) {
        DURING_PROBE.with_borrow_mut(|d| *d = Some(Box::new(action)));
    }

    pub(super) fn probe_info() -> Option<XeVulkanDriverInfo> {
        if let Some(action) = DURING_PROBE.with_borrow_mut(Option::take) {
            action();
        }
        PROBE.with_borrow(|p| *p)
    }
}

#[cfg(not(target_os = "android"))]
mod ffi {
    use super::{XeHostStats, XeVulkanDriverInfo};
    use crate::XeStatus;
    use core::ffi::{c_char, c_void};

    /// The stand-in's result for host call `name`: `CORE_NOT_LINKED` unless a test scripted it.
    fn called(name: &'static str, arg: Option<u32>) -> i32 {
        let status = XeStatus::CoreNotLinked as i32;
        #[cfg(test)]
        let status = super::seam::call(name, arg, status);
        #[cfg(not(test))]
        let _ = (name, arg);
        status
    }

    pub fn xe_host_is_linked() -> i32 {
        0
    }
    pub fn xe_host_start(_storage_root: *const c_char, _cache_root: *const c_char) -> i32 {
        called("start", None)
    }
    pub fn xe_host_set_surface(
        _native_window: *mut c_void,
        _width_px: u32,
        _height_px: u32,
    ) -> i32 {
        called("set_surface", None)
    }
    pub fn xe_host_launch(_host_path: *const c_char, _config_toml: *const c_char) -> i32 {
        called("launch", None)
    }
    pub fn xe_host_set_paused(paused: u8) -> i32 {
        called("set_paused", Some(u32::from(paused)))
    }
    pub fn xe_host_stop() -> i32 {
        called("stop", None)
    }
    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    pub fn xe_host_get_stats(out_stats: *mut XeHostStats) -> i32 {
        if out_stats.is_null() {
            return XeStatus::InvalidArg as i32;
        }
        // SAFETY: out_stats was checked non-null and points to caller-owned storage.
        unsafe {
            *out_stats = XeHostStats::default();
        }
        XeStatus::CoreNotLinked as i32
    }
    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    pub fn xe_host_last_error(out_utf8: *mut c_char, cap: usize) -> usize {
        if !out_utf8.is_null() && cap > 0 {
            // SAFETY: out_utf8 is non-null with at least cap (> 0) writable bytes.
            unsafe {
                *out_utf8 = 0;
            }
        }
        0
    }
    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    pub fn xe_host_probe_vulkan(out_info: *mut XeVulkanDriverInfo) -> i32 {
        if out_info.is_null() {
            return XeStatus::InvalidArg as i32;
        }
        #[cfg(test)]
        let info = super::seam::probe_info().unwrap_or_default();
        #[cfg(not(test))]
        let info = XeVulkanDriverInfo::default();
        // SAFETY: out_info was checked non-null and points to caller-owned storage.
        unsafe {
            *out_info = info;
        }
        called("probe_vulkan", None)
    }
    pub fn xe_host_save_pipeline_cache(timeout_ms: u32) -> i32 {
        called("save_pipeline_cache", Some(timeout_ms))
    }
    pub fn xe_host_ui_touch(_pointer_id: u32, action: u8, _x: f32, _y: f32) -> i32 {
        called("ui_touch", Some(u32::from(action)))
    }
    pub fn xe_host_ui_key(virtual_key: u16, down: u8) -> i32 {
        called(
            "ui_key",
            Some(u32::from(virtual_key) | (u32::from(down) << 16)),
        )
    }
    pub fn xe_host_ui_char(utf16: u16) -> i32 {
        called("ui_char", Some(u32::from(utf16)))
    }
    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    pub fn xe_host_ui_wants_text(out_wants: *mut u8) -> i32 {
        if out_wants.is_null() {
            return XeStatus::InvalidArg as i32;
        }
        // SAFETY: out_wants was checked non-null and points to caller-owned storage.
        unsafe {
            *out_wants = 0;
        }
        called("ui_wants_text", None)
    }
}

/// True when the Xenia core is linked into this library.
pub fn is_linked() -> bool {
    // SAFETY: no arguments; the host function is callable from any thread.
    unsafe { ffi::xe_host_is_linked() != 0 }
}

/// Converts a Rust string to a C string, `None` when it holds an interior NUL.
fn c_string(s: &str) -> Option<CString> {
    CString::new(s).ok()
}

pub fn start(storage_root: &str, cache_root: &str) -> i32 {
    let (Some(storage), Some(cache)) = (c_string(storage_root), c_string(cache_root)) else {
        return XeStatus::InvalidArg as i32;
    };
    // SAFETY: both pointers are NUL-terminated and outlive the call.
    unsafe { ffi::xe_host_start(storage.as_ptr(), cache.as_ptr()) }
}

/// Forwards the surface to the host; blocks until the host UI thread applied it.
pub fn set_surface(native_window: usize, width_px: u32, height_px: u32) -> i32 {
    // A null window detaches the surface; the host takes its own reference before returning.
    // SAFETY: the pointer is an ANativeWindow* the caller owns for the duration of this call.
    unsafe { ffi::xe_host_set_surface(native_window as *mut c_void, width_px, height_px) }
}

/// Starts a title; an empty `config_toml` keeps the existing config file.
pub fn launch(host_path: &str, config_toml: &str) -> i32 {
    let Some(path) = c_string(host_path) else {
        return XeStatus::InvalidArg as i32;
    };
    let Some(toml) = c_string(config_toml) else {
        return XeStatus::InvalidArg as i32;
    };
    let toml_ptr = if config_toml.is_empty() {
        core::ptr::null()
    } else {
        toml.as_ptr()
    };
    // SAFETY: path and toml are NUL-terminated and outlive the call; a null toml is allowed.
    unsafe { ffi::xe_host_launch(path.as_ptr(), toml_ptr) }
}

pub fn set_paused(paused: bool) -> i32 {
    // SAFETY: plain value argument.
    unsafe { ffi::xe_host_set_paused(u8::from(paused)) }
}

pub fn stop() -> i32 {
    // SAFETY: no arguments.
    unsafe { ffi::xe_host_stop() }
}

/// Host state and counters; the status is the host's return code.
pub fn stats() -> (i32, XeHostStats) {
    let mut out = XeHostStats::default();
    // SAFETY: out is a valid, writable XeHostStats.
    let rc = unsafe { ffi::xe_host_get_stats(&raw mut out) };
    (rc, out)
}

/// The host's last launch or setup error, empty when there is none.
pub fn last_error() -> String {
    let mut buf = vec![0u8; 256];
    for _ in 0..2 {
        // SAFETY: buf has buf.len() writable bytes; the host NUL-terminates when cap > 0.
        let full = unsafe { ffi::xe_host_last_error(buf.as_mut_ptr().cast::<c_char>(), buf.len()) };
        if full < buf.len() {
            buf.truncate(full);
            return String::from_utf8_lossy(&buf).into_owned();
        }
        buf = vec![0u8; full.saturating_add(1)];
    }
    String::new()
}

/// Creates a throw-away Vulkan instance through the injected loader and reports its driver.
pub fn probe_vulkan() -> (i32, XeVulkanDriverInfo) {
    let mut out = XeVulkanDriverInfo::default();
    // SAFETY: out is a valid, writable XeVulkanDriverInfo.
    let rc = unsafe { ffi::xe_host_probe_vulkan(&raw mut out) };
    (rc, out)
}

/// Asks the host cache worker to save the driver pipeline cache; 0 only queues the request.
pub fn save_pipeline_cache(timeout_ms: u32) -> i32 {
    // SAFETY: plain value argument; the host function is callable from any non-UI thread.
    unsafe { ffi::xe_host_save_pipeline_cache(timeout_ms) }
}

/// Queues a touch for the host window. `action` is 0 down, 1 up, 2 cancel, 3 move.
pub fn ui_touch(pointer_id: u32, action: u8, x: f32, y: f32) -> i32 {
    // SAFETY: plain value arguments; the host queues the event onto its UI thread.
    unsafe { ffi::xe_host_ui_touch(pointer_id, action, x, y) }
}

/// Queues a virtual-key press or release for the host window.
pub fn ui_key(virtual_key: u16, down: bool) -> i32 {
    // SAFETY: plain value arguments; the host queues the event onto its UI thread.
    unsafe { ffi::xe_host_ui_key(virtual_key, u8::from(down)) }
}

/// Queues one UTF-16 code unit for the focused `ImGui` text field.
pub fn ui_char(utf16: u16) -> i32 {
    // SAFETY: plain value argument; the host queues the event onto its UI thread.
    unsafe { ffi::xe_host_ui_char(utf16) }
}

/// 1 when a guest dialog wants text input, else 0. The status is the host's return code.
pub fn ui_wants_text() -> (i32, u8) {
    let mut wants = 0u8;
    // SAFETY: wants is a valid, writable u8.
    let rc = unsafe { ffi::xe_host_ui_wants_text(&raw mut wants) };
    (rc, wants)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_stats_layout_matches_c_header() {
        assert_eq!(core::mem::size_of::<XeHostStats>(), 24);
        assert_eq!(core::mem::align_of::<XeHostStats>(), 8);
        assert_eq!(core::mem::offset_of!(XeHostStats, fps_milli), 8);
        assert_eq!(core::mem::offset_of!(XeHostStats, title_id), 12);
        assert_eq!(core::mem::offset_of!(XeHostStats, state), 16);
    }

    #[test]
    fn vulkan_driver_info_layout_matches_c_header() {
        assert_eq!(core::mem::size_of::<XeVulkanDriverInfo>(), 792);
        assert_eq!(core::mem::align_of::<XeVulkanDriverInfo>(), 4);
        assert_eq!(core::mem::offset_of!(XeVulkanDriverInfo, driver_version), 4);
        assert_eq!(core::mem::offset_of!(XeVulkanDriverInfo, api_version), 8);
        assert_eq!(core::mem::offset_of!(XeVulkanDriverInfo, vendor_id), 12);
        assert_eq!(core::mem::offset_of!(XeVulkanDriverInfo, device_id), 16);
        assert_eq!(core::mem::offset_of!(XeVulkanDriverInfo, custom_loader), 20);
        assert_eq!(core::mem::offset_of!(XeVulkanDriverInfo, driver_name), 24);
        assert_eq!(core::mem::offset_of!(XeVulkanDriverInfo, driver_info), 280);
        assert_eq!(core::mem::offset_of!(XeVulkanDriverInfo, device_name), 536);
    }

    #[test]
    fn driver_info_text_stops_at_the_first_nul() {
        let mut field = [0u8; DRIVER_INFO_STRING_BYTES];
        field[..6].copy_from_slice(b"turnip");
        field[7] = b'x';
        assert_eq!(driver_info_text(&field), "turnip");
        let full = [b'a'; DRIVER_INFO_STRING_BYTES];
        assert_eq!(driver_info_text(&full).len(), DRIVER_INFO_STRING_BYTES);
    }

    #[test]
    fn stand_ins_report_core_not_linked() {
        let not_linked = XeStatus::CoreNotLinked as i32;
        assert!(!is_linked());
        assert_eq!(start("/a", "/b"), not_linked);
        assert_eq!(set_surface(0, 1, 1), not_linked);
        assert_eq!(launch("/x", ""), not_linked);
        assert_eq!(set_paused(true), not_linked);
        assert_eq!(stop(), not_linked);
        let (rc, stats) = stats();
        assert_eq!(rc, not_linked);
        assert_eq!(stats, XeHostStats::default());
        assert_eq!(last_error(), "");
        let (rc, info) = probe_vulkan();
        assert_eq!(rc, not_linked);
        assert_eq!(info, XeVulkanDriverInfo::default());
        assert_eq!(save_pipeline_cache(0), not_linked);
        assert_eq!(save_pipeline_cache(1500), not_linked);
        assert_eq!(start("a\0b", "/b"), XeStatus::InvalidArg as i32);
    }
}
