#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use core::sync::atomic::{AtomicUsize, Ordering};

/// Fallback page size (16 KiB, Galaxy Z Fold 7 kernel baseline) when `sysconf` is unavailable.
pub const DEFAULT_FALLBACK_PAGE_SIZE: usize = 16_384;

static CACHED_PAGE_SIZE: AtomicUsize = AtomicUsize::new(0);

#[cfg(all(unix, not(miri)))]
extern "C" {
    fn sysconf(name: core::ffi::c_int) -> core::ffi::c_long;
}

#[cfg(all(unix, not(miri)))]
fn query_os_page_size() -> usize {
    #[cfg(target_os = "android")]
    const SC_PAGESIZE: core::ffi::c_int = 0x0027;
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    const SC_PAGESIZE: core::ffi::c_int = 30;
    #[cfg(not(any(target_os = "android", target_os = "linux")))]
    const SC_PAGESIZE: core::ffi::c_int = 29;

    // SAFETY: sysconf(_SC_PAGESIZE) is a thread-safe POSIX query taking no pointers.
    let val = unsafe { sysconf(SC_PAGESIZE) };
    usize::try_from(val)
        .ok()
        .filter(|&sz| sz > 0 && sz.is_power_of_two())
        .unwrap_or(DEFAULT_FALLBACK_PAGE_SIZE)
}

#[cfg(any(not(unix), miri))]
fn query_os_page_size() -> usize {
    DEFAULT_FALLBACK_PAGE_SIZE
}

/// Returns the cached host OS page size in bytes (16384 on Galaxy Z Fold 7).
#[must_use]
pub fn host_page_size() -> usize {
    let cached = CACHED_PAGE_SIZE.load(Ordering::Relaxed);
    if cached != 0 {
        return cached;
    }
    let detected = query_os_page_size();
    CACHED_PAGE_SIZE.store(detected, Ordering::Relaxed);
    detected
}

/// Aligns `value` up to a multiple of `page_size`. Returns `None` on overflow or invalid page size.
#[must_use]
pub const fn align_up_with_page_size(value: usize, page_size: usize) -> Option<usize> {
    if page_size == 0 || !page_size.is_power_of_two() {
        return None;
    }
    let mask = page_size - 1;
    match value.checked_add(mask) {
        Some(v) => Some(v & !mask),
        None => None,
    }
}

/// Aligns `value` up to a multiple of `host_page_size()`. Returns `None` on overflow.
#[must_use]
pub fn align_up(value: usize) -> Option<usize> {
    align_up_with_page_size(value, host_page_size())
}

/// Returns `true` if `value` is a multiple of `host_page_size()`.
#[must_use]
pub fn is_page_aligned(value: usize) -> bool {
    value & (host_page_size() - 1) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_page_size_is_power_of_two() {
        let ps = host_page_size();
        assert!(ps > 0 && ps.is_power_of_two());
        assert_eq!(ps, host_page_size());
    }

    #[test]
    fn align_up_supports_16kib_and_64kib() {
        assert_eq!(align_up_with_page_size(0, 16_384), Some(0));
        assert_eq!(align_up_with_page_size(1, 16_384), Some(16_384));
        assert_eq!(align_up_with_page_size(16_384, 16_384), Some(16_384));
        assert_eq!(align_up_with_page_size(16_385, 16_384), Some(32_768));
        assert_eq!(align_up_with_page_size(1, 65_536), Some(65_536));
        assert_eq!(align_up_with_page_size(usize::MAX, 16_384), None);
        assert_eq!(align_up_with_page_size(100, 0), None);
        assert_eq!(align_up_with_page_size(100, 12_345), None);
    }
}
