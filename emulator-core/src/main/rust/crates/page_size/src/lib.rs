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
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub const MAP_PRIVATE: c_int = 0x02;
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub const MAP_ANONYMOUS: c_int = 0x20;
    pub const MFD_CLOEXEC: u32 = 0x0001;
    pub const MFD_EXEC: u32 = 0x0010;

    pub const EPERM: c_int = 1;
    pub const EINVAL: c_int = 22;
    pub const ENOMEM: c_int = 12;
    pub const EACCES: c_int = 13;
    pub const MADV_DONTNEED: c_int = 4;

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
        pub fn madvise(addr: *mut c_void, length: usize, advice: c_int) -> c_int;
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

/// Xenos maps guest 0xE0000000..=0xFFFFFFFF to physical memory one 4 KiB guest page higher.
pub const XENOS_E000_PHYSICAL_SKEW: u32 = 0x1000; // ALLOW_4KB_GUEST_OFFSET: ADR-0003

/// Mirrors upstream `NeedsPhysicalRemap()` (`a64_seq_util.h:300-302`): the bias is applied only
/// when the host allocation granularity is larger than the skew, because the host view of
/// `0xE0000000` then cannot start at the skewed file offset. On Android `allocation_granularity`
/// is `host_page_size()` (`memory_posix.cc:96`). Rust emits no guest code; this mirrors the rule
/// for tests and tooling only.
#[must_use]
pub const fn needs_physical_remap(allocation_granularity: usize) -> bool {
    allocation_granularity > XENOS_E000_PHYSICAL_SKEW as usize
}

/// Bias added to a 32-bit guest address before it is used as a host offset; mirrors
/// `ApplyPhysicalRemapW0` (`a64_seq_util.h:306-316`). Callers add it with `u32::wrapping_add`,
/// matching upstream's 32-bit `W`-register add.
#[must_use]
pub const fn e000_host_view_bias(guest_addr: u32, allocation_granularity: usize) -> u32 {
    if guest_addr >= 0xE000_0000 && needs_physical_remap(allocation_granularity) {
        XENOS_E000_PHYSICAL_SKEW
    } else {
        0
    }
}

/// Size above which [`ScratchMapping::discard`] returns the pages to the kernel. This is the
/// memory-architecture paper's 64 KiB policy for cached temporary buffers, not a page size.
pub const LARGE_BUFFER_DISCARD_BYTES: usize = 64 * 1024;

/// Private anonymous mapping owned by this value (`MAP_PRIVATE | MAP_ANONYMOUS`,
/// `PROT_READ | PROT_WRITE`), with a length rounded up to `host_page_size()`.
///
/// Only private mappings are used: on a `MAP_SHARED` memfd `MADV_DONTNEED` frees nothing because
/// the pages stay in the file. Guest RAM is never passed here. The type exists on Linux and
/// Android only.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[derive(Debug)]
pub struct ScratchMapping {
    ptr: core::ptr::NonNull<u8>,
    len: usize,
}

#[cfg(any(target_os = "linux", target_os = "android"))]
impl ScratchMapping {
    /// Maps `len` bytes rounded up to `host_page_size()`; the contents start zeroed.
    ///
    /// # Errors
    /// `STATUS_INVALID_ARG` for `len == 0`, `STATUS_OUT_OF_MEMORY` when rounding overflows or
    /// `mmap` fails.
    pub fn new(len: usize) -> Result<Self, i32> {
        if len == 0 {
            return Err(STATUS_INVALID_ARG);
        }
        let len = align_up_with(len, host_page_size()).ok_or(STATUS_OUT_OF_MEMORY)?;
        // SAFETY: a fresh anonymous private mapping with a null hint aliases no existing memory.
        let raw = unsafe {
            sys::mmap(
                ptr::null_mut(),
                len,
                sys::PROT_READ | sys::PROT_WRITE,
                sys::MAP_PRIVATE | sys::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        if raw == sys::MAP_FAILED {
            return Err(STATUS_OUT_OF_MEMORY);
        }
        let ptr = core::ptr::NonNull::new(raw.cast::<u8>()).ok_or(STATUS_OUT_OF_MEMORY)?;
        Ok(Self { ptr, len })
    }

    /// Mapped length in bytes, a multiple of `host_page_size()`.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Always `false`: a mapping is never empty.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        // SAFETY: `ptr..ptr+len` is a live RW mapping owned by `self`, and `&mut self` makes this the only reference.
        unsafe { core::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }

    /// `MADV_DONTNEED` over the whole mapping when `len() > LARGE_BUFFER_DISCARD_BYTES`, otherwise
    /// a no-op that keeps the contents. After a discard every byte reads as zero and the address
    /// range stays reserved.
    ///
    /// # Errors
    /// `STATUS_IO_ERROR` when `madvise` fails.
    pub fn discard(&mut self) -> Result<(), i32> {
        if self.len <= LARGE_BUFFER_DISCARD_BYTES {
            return Ok(());
        }
        // SAFETY: the whole page-aligned private mapping is owned by `self`; `&mut self` rules out live borrows of its bytes.
        let rc = unsafe {
            sys::madvise(
                self.ptr.as_ptr().cast::<c_void>(),
                self.len,
                sys::MADV_DONTNEED,
            )
        };
        if rc == 0 {
            Ok(())
        } else {
            Err(STATUS_IO_ERROR)
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
impl Drop for ScratchMapping {
    fn drop(&mut self) {
        // SAFETY: `ptr`/`len` describe the mapping created in `new`, unmapped exactly once here.
        let _ = unsafe { sys::munmap(self.ptr.as_ptr().cast::<c_void>(), self.len) };
    }
}

/// Handle to guest RAM that Rust reads and writes only through 8-byte atomics.
///
/// The base is stored as `UnsafeCell<u8>` and no method returns a reference, slice or pointer
/// into the range, so Rust never asserts immutability or uniqueness over memory that the JIT,
/// C++ or the GPU may write. No production code reads guest RAM from Rust (upstream C++ owns it);
/// the type is a tested building block. It is neither `Copy` nor `Clone`.
#[derive(Debug)]
pub struct GuestMemoryArena {
    base: core::ptr::NonNull<core::cell::UnsafeCell<u8>>,
    len: usize,
}

// SAFETY: every access goes through raw pointers and atomics; see `from_raw_parts`.
unsafe impl Send for GuestMemoryArena {}
// SAFETY: every access goes through raw pointers and atomics; see `from_raw_parts`.
unsafe impl Sync for GuestMemoryArena {}

impl GuestMemoryArena {
    /// Wraps `[base, base + len)` without creating any Rust reference to it. Returns `None` unless
    /// `base` is 8-byte aligned and `len` is a multiple of 8; this is checked in release builds.
    ///
    /// # Safety
    /// - `[base, base + len)` is one live mapping that stays mapped, and is not remapped, for the
    ///   whole lifetime of the returned value;
    /// - the mapping is readable, and writable if `write_u64_chunks` is used;
    /// - no Rust reference (`&`/`&mut` to `[u8]` or any other type) to any byte of the range
    ///   exists or is created while the value lives; Rust code touches the range only through
    ///   this type's methods;
    /// - code outside Rust (JIT, C++, GPU) that writes the range synchronises with Rust readers
    ///   only through the fence protocol of `read_u64_chunks`/`write_u64_chunks`; such writes are
    ///   outside the Rust memory model, and this type promises atomicity only for its own 8-byte
    ///   accesses.
    #[must_use]
    pub unsafe fn from_raw_parts(base: core::ptr::NonNull<u8>, len: usize) -> Option<Self> {
        if !base.cast::<u64>().as_ptr().is_aligned() || !len.is_multiple_of(8) {
            return None;
        }
        Some(Self {
            base: base.cast::<core::cell::UnsafeCell<u8>>(),
            len,
        })
    }

    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Start of the 8-byte chunk run `[offset, offset + 8 * chunks)`, or `None` when `offset` is
    /// not 8-byte aligned or the run leaves the arena.
    fn chunk_base(&self, offset: usize, chunks: usize) -> Option<*mut u64> {
        let end = chunks.checked_mul(8)?.checked_add(offset)?;
        if !offset.is_multiple_of(8) || end > self.len {
            return None;
        }
        // SAFETY: `offset <= end <= len`, so the result stays inside the mapping (`from_raw_parts`).
        let start = unsafe { self.base.as_ptr().cast::<u8>().add(offset) };
        // `from_raw_parts` requires an 8-byte aligned base and `offset` is a multiple of 8.
        #[allow(clippy::cast_ptr_alignment)]
        let start = start.cast::<u64>();
        Some(start)
    }

    /// Relaxed `AtomicU64` loads of `dst.len()` chunks starting at `offset`, then
    /// `fence(Acquire)`. Pairs with a writer that runs `fence(Release)` before its stores.
    ///
    /// # Errors
    /// `STATUS_INVALID_ARG` when `offset % 8 != 0` or the range leaves the arena.
    pub fn read_u64_chunks(&self, offset: usize, dst: &mut [u64]) -> Result<(), i32> {
        let start = self
            .chunk_base(offset, dst.len())
            .ok_or(STATUS_INVALID_ARG)?;
        for (i, slot) in dst.iter_mut().enumerate() {
            // SAFETY: chunk `i` lies in the range checked by `chunk_base`, is 8-byte aligned (base and offset are), and is only accessed atomically (`from_raw_parts`).
            let atom = unsafe { core::sync::atomic::AtomicU64::from_ptr(start.add(i)) };
            *slot = atom.load(Ordering::Relaxed);
        }
        core::sync::atomic::fence(Ordering::Acquire);
        Ok(())
    }

    /// `fence(Release)`, then relaxed `AtomicU64` stores of `src` starting at `offset`.
    ///
    /// # Errors
    /// `STATUS_INVALID_ARG` when `offset % 8 != 0` or the range leaves the arena.
    pub fn write_u64_chunks(&self, offset: usize, src: &[u64]) -> Result<(), i32> {
        let start = self
            .chunk_base(offset, src.len())
            .ok_or(STATUS_INVALID_ARG)?;
        core::sync::atomic::fence(Ordering::Release);
        for (i, &value) in src.iter().enumerate() {
            // SAFETY: chunk `i` lies in the range checked by `chunk_base`, is 8-byte aligned, writable, and only accessed atomically (`from_raw_parts`).
            let atom = unsafe { core::sync::atomic::AtomicU64::from_ptr(start.add(i)) };
            atom.store(value, Ordering::Relaxed);
        }
        Ok(())
    }
}

/// Volatile accessor for a 32-bit memory-mapped register, read and written only as a raw `u32`.
/// Callers turn values into enums with `TryFrom<u32>`, never with `transmute`.
///
/// There is no consumer: guest MMIO is handled by upstream's `MMIOHandler`
/// (`src/xenia/cpu/mmio_handler.h`). It is neither `Copy` nor `Clone`.
#[derive(Debug)]
pub struct MmioRegister<'a> {
    ptr: core::ptr::NonNull<u32>,
    _life: core::marker::PhantomData<&'a ()>,
}

impl MmioRegister<'_> {
    /// # Safety
    /// `ptr` is 4-byte aligned and valid for volatile `u32` reads and writes for `'a`, and reading
    /// or writing it has no effect beyond the register's own semantics.
    #[must_use]
    pub unsafe fn new(ptr: core::ptr::NonNull<u32>) -> Self {
        Self {
            ptr,
            _life: core::marker::PhantomData,
        }
    }

    #[must_use]
    pub fn read_raw(&self) -> u32 {
        // SAFETY: `new`'s contract makes `ptr` aligned and valid for volatile reads for the borrow.
        unsafe { core::ptr::read_volatile(self.ptr.as_ptr()) }
    }

    pub fn write_raw(&self, value: u32) {
        // SAFETY: `new`'s contract makes `ptr` aligned and valid for volatile writes for the borrow.
        unsafe { core::ptr::write_volatile(self.ptr.as_ptr(), value) }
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
    #[cfg_attr(miri, ignore = "memfd_create/mmap are not modelled by Miri")]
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
    #[cfg_attr(miri, ignore = "memfd_create/ftruncate are not modelled by Miri")]
    fn os_guest_memfd_sparse_allocation() {
        let mut fd = -1i32;
        // 4.5 GiB sparse guest arena (0x120000000 + page_size)
        let size = 0x1_2000_0000u64 + host_page_size() as u64;
        assert_eq!(xe_mem_create_guest_memfd(size, &raw mut fd), STATUS_OK);
        assert!(fd >= 0);
        OsMemoryOps.close_fd(fd);
    }

    #[test]
    fn e000_bias_mirrors_upstream_needs_physical_remap() {
        let skew = XENOS_E000_PHYSICAL_SKEW;
        assert_eq!(e000_host_view_bias(0xE000_0000, 1 << 12), 0);
        assert_eq!(e000_host_view_bias(0xE000_0000, 1 << 14), skew);
        assert_eq!(e000_host_view_bias(0xDFFF_FFFF, 1 << 14), 0);
        assert_eq!(e000_host_view_bias(0xFFFF_FFFF, 1 << 16), skew);
        assert_eq!(
            0xFFFF_FFFFu32.wrapping_add(e000_host_view_bias(0xFFFF_FFFF, 1 << 16)),
            skew - 1
        );
        assert!(!needs_physical_remap(1 << 12));
        assert!(needs_physical_remap(1 << 14));
        assert_eq!(
            e000_host_view_bias(0xE000_0000, host_page_size()) != 0,
            needs_physical_remap(host_page_size())
        );
    }

    /// Arena over 8-byte aligned atomic storage; the `Box` outlives every arena built from it.
    fn atomic_backing(chunks: usize) -> Box<[core::sync::atomic::AtomicU64]> {
        (0..chunks)
            .map(|_| core::sync::atomic::AtomicU64::new(0))
            .collect()
    }

    fn arena_over(backing: &[core::sync::atomic::AtomicU64]) -> GuestMemoryArena {
        let base = core::ptr::NonNull::from(backing).cast::<u8>();
        // SAFETY: `backing` is 8-byte aligned, a multiple of 8 bytes, outlives the arena in every test, and is touched only through the arena.
        unsafe { GuestMemoryArena::from_raw_parts(base, core::mem::size_of_val(backing)) }
            .expect("aligned backing")
    }

    #[test]
    fn guest_arena_rejects_misaligned_base_or_length() {
        let backing = atomic_backing(2);
        let base = core::ptr::NonNull::from(&*backing).cast::<u8>();
        // SAFETY: `backing` outlives every arena here, and each is dropped unused or rejected.
        unsafe {
            assert!(GuestMemoryArena::from_raw_parts(base, 12).is_none());
            assert!(GuestMemoryArena::from_raw_parts(base.add(4), 8).is_none());
            assert!(GuestMemoryArena::from_raw_parts(base, 16).is_some());
        }
    }

    #[test]
    fn guest_arena_chunk_round_trip_and_argument_checks() {
        let backing = atomic_backing(4);
        let arena = arena_over(&backing);
        assert_eq!(arena.len(), 32);
        arena
            .write_u64_chunks(8, &[0xDEAD_BEEF_CAFE_BABE, 0x0123_4567_89AB_CDEF])
            .expect("aligned write");
        let mut out = [0u64; 4];
        arena.read_u64_chunks(0, &mut out).expect("aligned read");
        assert_eq!(out, [0, 0xDEAD_BEEF_CAFE_BABE, 0x0123_4567_89AB_CDEF, 0]);

        let mut one = [0u64; 1];
        assert_eq!(arena.read_u64_chunks(4, &mut one), Err(STATUS_INVALID_ARG));
        assert_eq!(arena.read_u64_chunks(32, &mut one), Err(STATUS_INVALID_ARG));
        assert_eq!(arena.write_u64_chunks(24, &[1, 2]), Err(STATUS_INVALID_ARG));
        assert_eq!(
            arena.write_u64_chunks(usize::MAX - 7, &[1]),
            Err(STATUS_INVALID_ARG)
        );
        assert_eq!(arena.read_u64_chunks(32, &mut []), Ok(()));
    }

    /// One writer publishes a payload then a flag; the reader's acquire fence after seeing the
    /// flag must make the payload visible (the writer's release fence precedes the flag store).
    #[test]
    fn guest_arena_fence_pairing_publishes_payload_across_threads() {
        const PAYLOAD: [u64; 3] = [0x1111, 0x2222_2222, 0x3333_3333_3333];
        let backing = atomic_backing(4);
        let arena = arena_over(&backing);
        std::thread::scope(|s| {
            s.spawn(|| {
                arena.write_u64_chunks(8, &PAYLOAD).expect("payload");
                arena.write_u64_chunks(0, &[1]).expect("flag");
            });
            s.spawn(|| {
                let mut flag = [0u64; 1];
                loop {
                    arena.read_u64_chunks(0, &mut flag).expect("flag");
                    if flag[0] == 1 {
                        break;
                    }
                    std::thread::yield_now();
                }
                let mut payload = [0u64; 3];
                arena.read_u64_chunks(8, &mut payload).expect("payload");
                assert_eq!(payload, PAYLOAD);
            });
        });
    }

    #[test]
    fn mmio_register_reads_and_writes_raw_values() {
        let mut cell = 0x55AA_u32;
        let ptr = core::ptr::NonNull::from(&mut cell);
        {
            // SAFETY: `cell` is aligned, lives past the register, and is not otherwise accessed while it exists.
            let reg = unsafe { MmioRegister::new(ptr) };
            assert_eq!(reg.read_raw(), 0x55AA);
            reg.write_raw(0xFFFF_FFFF);
            assert_eq!(reg.read_raw(), u32::MAX);
        }
        assert_eq!(cell, u32::MAX);
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[test]
    #[cfg_attr(miri, ignore = "mmap/madvise are not modelled by Miri")]
    fn scratch_mapping_discard_zeroes_large_mappings_only() {
        let ps = host_page_size();
        assert_eq!(ScratchMapping::new(0).unwrap_err(), STATUS_INVALID_ARG);

        let mut big = ScratchMapping::new(1 << 20).expect("map 1 MiB");
        assert_eq!(big.len() % ps, 0);
        assert!(big.len() >= 1 << 20);
        big.as_mut_slice().fill(0xA5);
        big.discard().expect("discard");
        assert!(big.as_mut_slice().iter().all(|&b| b == 0));

        let mut small = ScratchMapping::new(ps + 1).expect("map");
        assert_eq!(small.len(), 2 * ps);
        small.as_mut_slice().fill(0x5A);
        small.discard().expect("no-op");
        if small.len() <= LARGE_BUFFER_DISCARD_BYTES {
            assert!(small.as_mut_slice().iter().all(|&b| b == 0x5A));
        }
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[test]
    #[cfg_attr(miri, ignore = "mmap/madvise are not modelled by Miri")]
    fn scratch_mapping_discard_threshold_is_exclusive_at_64k() {
        let ps = host_page_size();
        let mut at = ScratchMapping::new(LARGE_BUFFER_DISCARD_BYTES).expect("map 64 KiB");
        at.as_mut_slice().fill(0x3C);
        at.discard().expect("discard");
        if at.len() == LARGE_BUFFER_DISCARD_BYTES {
            assert!(at.as_mut_slice().iter().all(|&b| b == 0x3C));
        }

        let mut above = ScratchMapping::new(LARGE_BUFFER_DISCARD_BYTES + 1).expect("map");
        assert_eq!(
            above.len(),
            (LARGE_BUFFER_DISCARD_BYTES + 1).next_multiple_of(ps)
        );
        above.as_mut_slice().fill(0x3C);
        above.discard().expect("discard");
        assert!(above.as_mut_slice().iter().all(|&b| b == 0));
    }
}
