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

#[cfg(target_os = "android")]
mod ffi {
    use super::XeHostStats;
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
    }
}

#[cfg(not(target_os = "android"))]
mod ffi {
    use super::XeHostStats;
    use crate::XeStatus;
    use core::ffi::{c_char, c_void};

    pub fn xe_host_is_linked() -> i32 {
        0
    }
    pub fn xe_host_start(_storage_root: *const c_char, _cache_root: *const c_char) -> i32 {
        XeStatus::CoreNotLinked as i32
    }
    pub fn xe_host_set_surface(
        _native_window: *mut c_void,
        _width_px: u32,
        _height_px: u32,
    ) -> i32 {
        XeStatus::CoreNotLinked as i32
    }
    pub fn xe_host_launch(_host_path: *const c_char, _config_toml: *const c_char) -> i32 {
        XeStatus::CoreNotLinked as i32
    }
    pub fn xe_host_set_paused(_paused: u8) -> i32 {
        XeStatus::CoreNotLinked as i32
    }
    pub fn xe_host_stop() -> i32 {
        XeStatus::CoreNotLinked as i32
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
        assert_eq!(start("a\0b", "/b"), XeStatus::InvalidArg as i32);
    }
}
