#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use core::ffi::{c_char, CStr};
use core::mem::size_of;

/// Unified panic-free FFI status codes matching `docs/architecture/contracts/ffi/README.md`.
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

const HELLO_MSG: &CStr = c"hello_from_rust:xenia-fold7-m0";

/// Returns a static NUL-terminated greeting string proving the M0 Rust -> C++ -> JNI path.
#[no_mangle]
pub extern "C" fn xe_hello_from_rust() -> *const c_char {
    HELLO_MSG.as_ptr()
}

/// Returns the cached host OS page size in bytes (16384 on Galaxy Z Fold 7).
#[no_mangle]
pub extern "C" fn xe_page_size_bytes() -> usize {
    page_size::host_page_size()
}

/// Aligns `value` up to `host_page_size()`; returns 0 on overflow.
#[no_mangle]
pub extern "C" fn xe_page_align_up(value: usize) -> usize {
    page_size::align_up(value).unwrap_or(0)
}

/// Returns `size_of::<TelemetryRingHeader>()` (192 bytes) for wire-parity checks.
#[no_mangle]
pub extern "C" fn xe_telemetry_header_size() -> usize {
    size_of::<telemetry_ring::TelemetryRingHeader>()
}

/// Returns `size_of::<TelemetrySlot>()` (64 bytes) for wire-parity checks.
#[no_mangle]
pub extern "C" fn xe_telemetry_slot_size() -> usize {
    size_of::<telemetry_ring::TelemetrySlot>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_from_rust_returns_expected_cstr() {
        let ptr = xe_hello_from_rust();
        assert!(!ptr.is_null());
        // SAFETY: xe_hello_from_rust returns a pointer to static NUL-terminated HELLO_MSG.
        let s = unsafe { CStr::from_ptr(ptr) }.to_str().expect("valid utf8");
        assert_eq!(s, "hello_from_rust:xenia-fold7-m0");
    }

    #[test]
    fn wire_sizes_and_page_size_ffi() {
        assert_eq!(xe_telemetry_header_size(), 192);
        assert_eq!(xe_telemetry_slot_size(), 64);
        let ps = xe_page_size_bytes();
        assert!(ps > 0 && ps.is_power_of_two());
        assert_eq!(xe_page_align_up(1), ps);
    }

    #[test]
    fn workspace_crates_linked() {
        assert_eq!(
            adpf_governor::classify_thermal_headroom(0.5),
            adpf_governor::ThermalTier::Cool
        );
        assert!(audio_pipeline::AudioSpscRing::new(8).is_some());
        assert!(exception_bridge::is_fault_in_range(16, 0, 64));
        assert!((input_mapper::apply_deadzone(0.0, 0.1)).abs() < f32::EPSILON);
        assert!(pipeline_cache_store::PipelineLruIndex::new(64).is_empty());
        assert!(saf_vfs::SafFdHandle::from_raw(3).is_some());
        assert!(turnip_loader::is_safe_zip_member_path(
            "libvulkan_freedreno.so"
        ));
        assert!(writewatch_tracker::WriteWatchBitmap::with_page_size(65_536, 16_384).is_some());
        assert!(xex_iso_reader::has_xex2_magic(b"XEX2"));
    }
}
