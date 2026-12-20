#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use core::ffi::c_void;
use core::ptr;
use core::sync::atomic::{AtomicUsize, Ordering};

/// Fallback page size (16 KiB) used only if `sysconf(_SC_PAGESIZE)` fails or on non-Unix hosts.
const FALLBACK_PAGE_SIZE: usize = 16_384;

/// Unified status codes mirrored from `contracts/ffi/README.md`.
pub const STATUS_OK: i32 = 0;
pub const STATUS_INVALID_ARG: i32 = -1;
pub const STATUS_OUT_OF_MEMORY: i32 = -4;
pub const STATUS_IO_ERROR: i32 = -5;
pub const STATUS_PERMISSION_DENIED: i32 = -6;
pub const STATUS_JIT_WX_MAPPING_DENIED: i32 = -7;

/// Dual-mapped RW/RX JIT memory region (never RWX).
#[repr(C)]
#[allow(clippy::pub_underscore_fields)]
#[derive(Debug)]
pub struct XeWxMapping {
    pub memfd: i32,
    pub _pad: i32,
    pub rw_base: *mut u8,
    pub rx_base: *const u8,
    pub size_bytes: usize,
}

impl Default for XeWxMapping {
    fn default() -> Self {
        Self {
            memfd: -1,
            _pad: 0,
            rw_base: ptr::null_mut(),
            rx_base: ptr::null(),
            size_bytes: 0,
        }
    }
}

static CACHED_PAGE_SIZE: AtomicUsize = AtomicUsize::new(0);

#[cfg(unix)]
mod sys {
    use core::ffi::{c_char, c_int, c_long, c_void};

    #[cfg(target_os = "android")]
    pub const SC_PAGESIZE: c_int = 39;
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    pub const SC_PAGESIZE: c_int = 30;
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    pub const SC_PAGESIZE: c_int = 29;

    pub const PROT_READ: c_int = 0x1;
    pub const PROT_WRITE: c_int = 0x2;
    pub const PROT_EXEC: c_int = 0x4;
    pub const MAP_SHARED: c_int = 0x01;
    pub const MFD_CLOEXEC: u32 = 0x0001;
    pub const MFD_EXEC: u32 = 0x0010;

    pub const EPERM: c_int = 1;
    pub const EINVAL: c_int = 22;
    pub const ENOMEM: c_int = 12;
    pub const EACCES: c_int = 13;

    pub const MAP_FAILED: *mut c_void = usize::MAX as *mut c_void;

    extern "C" {
        pub fn sysconf(name: c_int) -> c_long;
        pub fn close(fd: c_int) -> c_int;
        pub fn ftruncate(fd: c_int, length: i64) -> c_int;
        pub fn mmap(
            addr: *mut c_void,
            length: usize,
            prot: c_int,
            flags: c_int,
            fd: c_int,
            offset: i64,
        ) -> *mut c_void;
        pub fn munmap(addr: *mut c_void, length: usize) -> c_int;
        #[cfg(any(target_os = "linux", target_os = "android"))]
        pub fn memfd_create(name: *const c_char, flags: u32) -> c_int;
    }
}

#[cfg(unix)]
fn query_os_page_size() -> usize {
    // SAFETY: sysconf(_SC_PAGESIZE) is a thread-safe POSIX query with no pointer arguments.
    let raw = unsafe { sys::sysconf(sys::SC_PAGESIZE) };
    usize::try_from(raw)
        .ok()
        .filter(|&v| v > 0 && v.is_power_of_two())
        .unwrap_or(FALLBACK_PAGE_SIZE)
}

#[cfg(not(unix))]
fn query_os_page_size() -> usize {
    FALLBACK_PAGE_SIZE
}

/// Returns the runtime host page size via cached `sysconf(_SC_PAGESIZE)`.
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

/// Aligns `value` up to a power-of-two `page_size`. Returns `None` on invalid page size or overflow.
#[must_use]
pub const fn align_up_with(value: usize, page_size: usize) -> Option<usize> {
    if page_size == 0 || !page_size.is_power_of_two() {
        return None;
    }
    let mask = page_size - 1;
    match value.checked_add(mask) {
        Some(v) => Some(v & !mask),
        None => None,
    }
}

/// Aligns `value` up to a power-of-two `page_size` for `u64` offsets/sizes.
#[must_use]
pub const fn align_up_u64_with(value: u64, page_size: u64) -> Option<u64> {
    if page_size == 0 || !page_size.is_power_of_two() {
        return None;
    }
    let mask = page_size - 1;
    match value.checked_add(mask) {
        Some(v) => Some(v & !mask),
        None => None,
    }
}

/// Aligns `value` down to a power-of-two `page_size`. Returns `None` on invalid page size.
#[must_use]
pub const fn align_down_with(value: usize, page_size: usize) -> Option<usize> {
    if page_size == 0 || !page_size.is_power_of_two() {
        return None;
    }
    Some(value & !(page_size - 1))
}

/// Checks whether `value` is aligned to a power-of-two `page_size`.
#[must_use]
pub const fn is_aligned_with(value: usize, page_size: usize) -> bool {
    page_size != 0 && page_size.is_power_of_two() && (value & (page_size - 1)) == 0
}

/// Computes the number of pages of size `page_size` required to cover `byte_len`.
#[must_use]
pub const fn pages_for_bytes_with(byte_len: u64, page_size: u64) -> Option<u64> {
    if page_size == 0 || !page_size.is_power_of_two() {
        return None;
    }
    match align_up_u64_with(byte_len, page_size) {
        Some(aligned) => Some(aligned / page_size),
        None => None,
    }
}

/// Aligns `value` up to `host_page_size()`. Returns `0` on overflow.
#[must_use]
pub fn align_up(value: usize) -> usize {
    align_up_with(value, host_page_size()).unwrap_or(0)
}

/// OS memory-mapping abstraction enabling deterministic fault-injection tests (e.g. `SELinux` `EACCES`).
pub trait MemoryOps {
    /// Creates an anonymous `memfd` sized to `size_bytes`.
    ///
    /// # Errors
    /// Returns raw POSIX `errno` on failure.
    fn create_memfd(&self, name: &core::ffi::CStr, size_bytes: u64) -> Result<i32, i32>;

    /// Maps `memfd` with read/write permissions (`PROT_READ | PROT_WRITE`).
    ///
    /// # Errors
    /// Returns raw POSIX `errno` on failure.
    fn map_rw(&self, fd: i32, size_bytes: usize) -> Result<*mut u8, i32>;

    /// Maps `memfd` with read/execute permissions (`PROT_READ | PROT_EXEC`, never RWX).
    ///
    /// # Errors
    /// Returns raw POSIX `errno` on failure.
    fn map_rx(&self, fd: i32, size_bytes: usize, hint_addr: usize) -> Result<*const u8, i32>;

    /// Unmaps a previously mapped region.
    ///
    /// # Errors
    /// Returns raw POSIX `errno` on failure.
    fn unmap(&self, addr: *mut c_void, size_bytes: usize) -> Result<(), i32>;

    /// Closes a file descriptor.
    fn close_fd(&self, fd: i32);
}

/// Production Linux/Android `MemoryOps` backed by `memfd_create`, `ftruncate`, and `mmap`.
#[derive(Debug, Default, Clone, Copy)]
pub struct OsMemoryOps;

#[cfg(any(target_os = "linux", target_os = "android"))]
fn last_errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(-1)
}

/// Creates a memfd with `MFD_EXEC` so it stays mappable executable under `vm.memfd_noexec`;
/// kernels older than 6.3 reject the flag with `EINVAL`, so the call is retried without it.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn memfd_create_exec_with_fallback(
    mut create: impl FnMut(u32) -> Result<i32, i32>,
) -> Result<i32, i32> {
    match create(sys::MFD_CLOEXEC | sys::MFD_EXEC) {
        Err(sys::EINVAL) => create(sys::MFD_CLOEXEC),
        other => other,
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
impl MemoryOps for OsMemoryOps {
    fn create_memfd(&self, name: &core::ffi::CStr, size_bytes: u64) -> Result<i32, i32> {
        let Ok(len_i64) = i64::try_from(size_bytes) else {
            return Err(sys::ENOMEM);
        };
        let fd = memfd_create_exec_with_fallback(|flags| {
            // SAFETY: name is a valid NUL-terminated CStr; flags are valid Linux memfd flags.
            let fd = unsafe { sys::memfd_create(name.as_ptr(), flags) };
            if fd < 0 {
                Err(last_errno())
            } else {
                Ok(fd)
            }
        })?;
        // SAFETY: fd is a freshly created valid memfd owned by this function.
        let tr = unsafe { sys::ftruncate(fd, len_i64) };
        if tr != 0 {
            let err = last_errno();
            // SAFETY: fd is valid and owned by this function; closing on error path prevents leak.
            unsafe {
                sys::close(fd);
            }
            return Err(err);
        }
        Ok(fd)
    }

    fn map_rw(&self, fd: i32, size_bytes: usize) -> Result<*mut u8, i32> {
        // SAFETY: fd is a valid memfd; MAP_SHARED with PROT_READ|PROT_WRITE is non-executable RW view.
        let ptr = unsafe {
            sys::mmap(
                ptr::null_mut(),
                size_bytes,
                sys::PROT_READ | sys::PROT_WRITE,
                sys::MAP_SHARED,
                fd,
                0,
            )
        };
        if ptr == sys::MAP_FAILED {
            Err(last_errno())
        } else {
            Ok(ptr.cast::<u8>())
        }
    }

    fn map_rx(&self, fd: i32, size_bytes: usize, hint_addr: usize) -> Result<*const u8, i32> {
        let hint = hint_addr as *mut c_void;
        // SAFETY: fd is a valid memfd; PROT_READ|PROT_EXEC enforces W^X (never writable).
        let ptr = unsafe {
            sys::mmap(
                hint,
                size_bytes,
                sys::PROT_READ | sys::PROT_EXEC,
                sys::MAP_SHARED,
                fd,
                0,
            )
        };
        if ptr == sys::MAP_FAILED {
            Err(last_errno())
        } else {
            Ok(ptr.cast::<u8>())
        }
    }

    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    fn unmap(&self, addr: *mut c_void, size_bytes: usize) -> Result<(), i32> {
        if addr.is_null() || size_bytes == 0 {
            return Ok(());
        }
        // SAFETY: caller transfers valid mmap base address and byte length to munmap.
        let rc = unsafe { sys::munmap(addr, size_bytes) };
        if rc == 0 {
            Ok(())
        } else {
            Err(last_errno())
        }
    }

    fn close_fd(&self, fd: i32) {
        if fd >= 0 {
            // SAFETY: fd is owned by the caller and closed exactly once.
            unsafe {
                sys::close(fd);
            }
        }
    }
}

/// Creates a sparse guest `memfd` aligned up to `page_size`.
///
/// # Errors
/// Returns `(XeStatus, raw_errno)` on invalid arguments or OS error.
pub fn create_guest_memfd_with<M: MemoryOps>(
    ops: &M,
    size_bytes: u64,
    page_size: u64,
) -> Result<i32, (i32, i32)> {
    if size_bytes == 0 {
        return Err((STATUS_INVALID_ARG, 0));
    }
    let Some(aligned) = align_up_u64_with(size_bytes, page_size) else {
        return Err((STATUS_OUT_OF_MEMORY, 0));
    };
    ops.create_memfd(c"xenia_guest_ram", aligned)
        .map_err(|errno| (errno_to_status(errno, false), errno))
}

/// Creates a dual-mapped RW/RX JIT `memfd` (never RWX) with OS-chosen VA fallback.
///
/// # Errors
/// Returns `(XeStatus, raw_errno)`, specifically `STATUS_JIT_WX_MAPPING_DENIED` on `EACCES`/`EPERM`.
#[allow(clippy::similar_names)]
pub fn map_wx_jit_with<M: MemoryOps>(
    ops: &M,
    size_bytes: usize,
    preferred_rx_addr: usize,
    page_size: usize,
) -> Result<XeWxMapping, (i32, i32)> {
    if size_bytes == 0 {
        return Err((STATUS_INVALID_ARG, 0));
    }
    let Some(aligned) = align_up_with(size_bytes, page_size) else {
        return Err((STATUS_OUT_OF_MEMORY, 0));
    };
    let Ok(aligned_u64) = u64::try_from(aligned) else {
        return Err((STATUS_OUT_OF_MEMORY, 0));
    };
    let fd = ops
        .create_memfd(c"xenia_jit_wx", aligned_u64)
        .map_err(|errno| (errno_to_status(errno, false), errno))?;

    let rw_base = match ops.map_rw(fd, aligned) {
        Ok(p) => p,
        Err(errno) => {
            ops.close_fd(fd);
            return Err((errno_to_status(errno, false), errno));
        }
    };

    let rx_res = if preferred_rx_addr != 0 {
        match ops.map_rx(fd, aligned, preferred_rx_addr) {
            Ok(p) => Ok(p),
            Err(errno) if is_wx_denied_errno(errno) => Err(errno),
            Err(_) => ops.map_rx(fd, aligned, 0),
        }
    } else {
        ops.map_rx(fd, aligned, 0)
    };

    match rx_res {
        Ok(rx_base) => Ok(XeWxMapping {
            memfd: fd,
            _pad: 0,
            rw_base,
            rx_base,
            size_bytes: aligned,
        }),
        Err(errno) => {
            let _ = ops.unmap(rw_base.cast::<c_void>(), aligned);
            ops.close_fd(fd);
            Err((errno_to_status(errno, true), errno))
        }
    }
}

/// Unmaps both RW and RX aliases and closes the backing `memfd`.
pub fn unmap_wx_jit_with<M: MemoryOps>(ops: &M, mapping: &mut XeWxMapping) -> i32 {
    let mut rc = STATUS_OK;
    if !mapping.rx_base.is_null() && mapping.size_bytes > 0 {
        if ops
            .unmap(
                mapping.rx_base.cast_mut().cast::<c_void>(),
                mapping.size_bytes,
            )
            .is_err()
        {
            rc = STATUS_IO_ERROR;
        }
        mapping.rx_base = ptr::null();
    }
    if !mapping.rw_base.is_null() && mapping.size_bytes > 0 {
        if ops
            .unmap(mapping.rw_base.cast::<c_void>(), mapping.size_bytes)
            .is_err()
        {
            rc = STATUS_IO_ERROR;
        }
        mapping.rw_base = ptr::null_mut();
    }
    if mapping.memfd >= 0 {
        ops.close_fd(mapping.memfd);
        mapping.memfd = -1;
    }
    mapping.size_bytes = 0;
    rc
}

#[cfg(unix)]
const fn is_wx_denied_errno(errno: i32) -> bool {
    errno == sys::EACCES || errno == sys::EPERM
}

#[cfg(not(unix))]
const fn is_wx_denied_errno(errno: i32) -> bool {
    errno == 13 || errno == 1
}

#[cfg(unix)]
const fn errno_to_status(errno: i32, is_rx_map: bool) -> i32 {
    if is_rx_map && is_wx_denied_errno(errno) {
        STATUS_JIT_WX_MAPPING_DENIED
    } else if errno == sys::ENOMEM {
        STATUS_OUT_OF_MEMORY
    } else if errno == sys::EACCES || errno == sys::EPERM {
        STATUS_PERMISSION_DENIED
    } else {
        STATUS_IO_ERROR
    }
}

#[cfg(not(unix))]
const fn errno_to_status(errno: i32, is_rx_map: bool) -> i32 {
    if is_rx_map && is_wx_denied_errno(errno) {
        STATUS_JIT_WX_MAPPING_DENIED
    } else {
        STATUS_IO_ERROR
    }
}

/// FFI export: returns runtime host page size in bytes.
#[no_mangle]
pub extern "C" fn xe_page_size_bytes() -> usize {
    host_page_size()
}

/// FFI export: aligns `value` up to host page size, returning 0 on overflow.
#[no_mangle]
pub extern "C" fn xe_page_align_up(value: usize) -> usize {
    align_up(value)
}

/// FFI export (Patch P2): creates sparse guest `memfd`.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_mem_create_guest_memfd(size_bytes: u64, out_fd: *mut i32) -> i32 {
    if out_fd.is_null() {
        return STATUS_INVALID_ARG;
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        let ps = host_page_size() as u64;
        match create_guest_memfd_with(&OsMemoryOps, size_bytes, ps) {
            Ok(fd) => {
                // SAFETY: out_fd was checked non-null and is caller-owned out parameter.
                unsafe {
                    *out_fd = fd;
                }
                STATUS_OK
            }
            Err((status, _)) => status,
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    {
        let _ = size_bytes;
        STATUS_IO_ERROR
    }
}

/// FFI export (Patch P3): creates dual-mapped RW/RX JIT `memfd` (never RWX).
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_mem_map_wx_jit(
    size_bytes: usize,
    preferred_rx_addr: usize,
    out_mapping: *mut XeWxMapping,
    out_errno: *mut i32,
) -> i32 {
    if out_mapping.is_null() {
        return STATUS_INVALID_ARG;
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        let ps = host_page_size();
        match map_wx_jit_with(&OsMemoryOps, size_bytes, preferred_rx_addr, ps) {
            Ok(mapping) => {
                // SAFETY: out_mapping was checked non-null and is caller-owned.
                unsafe {
                    *out_mapping = mapping;
                }
                if !out_errno.is_null() {
                    // SAFETY: out_errno was checked non-null.
                    unsafe {
                        *out_errno = 0;
                    }
                }
                STATUS_OK
            }
            Err((status, errno)) => {
                if !out_errno.is_null() {
                    // SAFETY: out_errno was checked non-null.
                    unsafe {
                        *out_errno = errno;
                    }
                }
                status
            }
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    {
        let _ = (size_bytes, preferred_rx_addr, out_errno);
        STATUS_IO_ERROR
    }
}

/// FFI export: unmaps RW and RX views and closes `memfd`.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_mem_unmap_wx_jit(mapping: *mut XeWxMapping) -> i32 {
    if mapping.is_null() {
        return STATUS_INVALID_ARG;
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        // SAFETY: mapping was checked non-null and caller transfers exclusive mutable access.
        let m = unsafe { &mut *mapping };
        unmap_wx_jit_with(&OsMemoryOps, m)
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    {
        STATUS_IO_ERROR
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicBool, AtomicUsize};

    const PAGE_4K: usize = 1usize << 12;
    const PAGE_16K: usize = 16_384;
    const PAGE_64K: usize = 65_536;

    #[test]
    fn detects_valid_power_of_two_page_size() {
        let ps = host_page_size();
        assert!(ps > 0 && ps.is_power_of_two());
        assert_eq!(ps, xe_page_size_bytes());
    }

    #[test]
    fn parameterized_alignment_4k_16k_64k() {
        for ps in [PAGE_4K, PAGE_16K, PAGE_64K] {
            assert_eq!(align_up_with(0, ps), Some(0));
            assert_eq!(align_up_with(1, ps), Some(ps));
            assert_eq!(align_up_with(ps, ps), Some(ps));
            assert_eq!(align_up_with(ps + 1, ps), Some(ps * 2));
            assert_eq!(align_down_with(ps + 123, ps), Some(ps));
            assert!(is_aligned_with(ps * 3, ps));
            assert!(!is_aligned_with(ps * 3 + 1, ps));
            assert_eq!(align_up_with(usize::MAX, ps), None);
            assert_eq!(
                pages_for_bytes_with((ps as u64) * 5 + 1, ps as u64),
                Some(6)
            );
        }
        assert_eq!(align_up_with(128, 0), None);
        assert_eq!(align_up_with(128, 12_000), None);
    }

    struct FaultInjectMemoryOps {
        fail_rx_errno: Option<i32>,
        fail_hint_once: AtomicBool,
        closed_fds: AtomicUsize,
        unmap_calls: AtomicUsize,
    }

    impl MemoryOps for FaultInjectMemoryOps {
        fn create_memfd(&self, _name: &core::ffi::CStr, _size_bytes: u64) -> Result<i32, i32> {
            Ok(42)
        }

        fn map_rw(&self, _fd: i32, _size_bytes: usize) -> Result<*mut u8, i32> {
            Ok(0x1000_0000usize as *mut u8)
        }

        fn map_rx(&self, _fd: i32, _size_bytes: usize, hint_addr: usize) -> Result<*const u8, i32> {
            if let Some(errno) = self.fail_rx_errno {
                return Err(errno);
            }
            if hint_addr != 0 && self.fail_hint_once.swap(false, Ordering::SeqCst) {
                return Err(12); // ENOMEM at preferred hint -> trigger OS fallback
            }
            Ok(0x2000_0000usize as *const u8)
        }

        fn unmap(&self, _addr: *mut c_void, _size_bytes: usize) -> Result<(), i32> {
            self.unmap_calls.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        fn close_fd(&self, _fd: i32) {
            self.closed_fds.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn wx_jit_selinux_eacces_returns_denied_and_cleans_up() {
        let ops = FaultInjectMemoryOps {
            fail_rx_errno: Some(13), // EACCES
            fail_hint_once: AtomicBool::new(false),
            closed_fds: AtomicUsize::new(0),
            unmap_calls: AtomicUsize::new(0),
        };
        let err = map_wx_jit_with(&ops, 32_768, 0xA000_0000, PAGE_16K).unwrap_err();
        assert_eq!(err, (STATUS_JIT_WX_MAPPING_DENIED, 13));
        assert_eq!(ops.unmap_calls.load(Ordering::SeqCst), 1);
        assert_eq!(ops.closed_fds.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn wx_jit_preferred_hint_fallback_succeeds() {
        let ops = FaultInjectMemoryOps {
            fail_rx_errno: None,
            fail_hint_once: AtomicBool::new(true),
            closed_fds: AtomicUsize::new(0),
            unmap_calls: AtomicUsize::new(0),
        };
        let mut mapping = map_wx_jit_with(&ops, 20_000, 0xA000_0000, PAGE_16K).expect("mapped");
        assert_eq!(mapping.size_bytes, 32_768);
        assert_eq!(unmap_wx_jit_with(&ops, &mut mapping), STATUS_OK);
        assert_eq!(ops.unmap_calls.load(Ordering::SeqCst), 2);
        assert_eq!(ops.closed_fds.load(Ordering::SeqCst), 1);
        assert_eq!(mapping.memfd, -1);
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[test]
    fn memfd_exec_flag_requested_first_and_dropped_on_einval() {
        let mut seen = Vec::new();
        let rc = memfd_create_exec_with_fallback(|flags| {
            seen.push(flags);
            if flags & sys::MFD_EXEC != 0 {
                Err(sys::EINVAL)
            } else {
                Ok(7)
            }
        });
        assert_eq!(rc, Ok(7));
        assert_eq!(
            seen,
            vec![sys::MFD_CLOEXEC | sys::MFD_EXEC, sys::MFD_CLOEXEC]
        );

        let mut calls = 0;
        let rc = memfd_create_exec_with_fallback(|_| {
            calls += 1;
            Err(sys::ENOMEM)
        });
        assert_eq!(rc, Err(sys::ENOMEM));
        assert_eq!(calls, 1);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn os_dual_mapped_wx_memfd_shares_backing_bytes() {
        let ps = host_page_size();
        let mut mapping = XeWxMapping::default();
        let mut errno = 0i32;
        let rc = xe_mem_map_wx_jit(ps, 0, &raw mut mapping, &raw mut errno);
        assert_eq!(rc, STATUS_OK, "errno={errno}");
        assert!(mapping.memfd >= 0);
        assert!(!mapping.rw_base.is_null());
        assert!(!mapping.rx_base.is_null());
        assert_ne!(mapping.rw_base.cast_const(), mapping.rx_base);

        // SAFETY: rw_base and rx_base are valid dual mappings of the same memfd of length ps.
        unsafe {
            *mapping.rw_base = 0x5A;
            assert_eq!(*mapping.rx_base, 0x5A);
        }
        assert_eq!(xe_mem_unmap_wx_jit(&raw mut mapping), STATUS_OK);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn os_guest_memfd_sparse_allocation() {
        let mut fd = -1i32;
        // 4.5 GiB sparse guest arena (0x120000000 + page_size)
        let size = 0x1_2000_0000u64 + host_page_size() as u64;
        assert_eq!(xe_mem_create_guest_memfd(size, &raw mut fd), STATUS_OK);
        assert!(fd >= 0);
        OsMemoryOps.close_fd(fd);
    }
}
