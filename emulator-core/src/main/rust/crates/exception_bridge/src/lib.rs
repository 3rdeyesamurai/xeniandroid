#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use core::ffi::c_void;
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering};

pub const STATUS_OK: i32 = 0;
pub const STATUS_INVALID_ARG: i32 = -1;
pub const STATUS_ALREADY_INITIALIZED: i32 = -3;
pub const STATUS_NOT_INITIALIZED: i32 = -2;
pub const STATUS_OUT_OF_MEMORY: i32 = -4;
pub const STATUS_IO_ERROR: i32 = -5;

/// Minimum signal alternate stack size (64 KiB, aligned up to host page size).
pub const MIN_ALTSTACK_BYTES: usize = 65_536;

/// Callback invoked inside `SIGSEGV`/`SIGBUS` handler to delegate ARM64 ESR decoding to C++.
/// MUST be `[ASYNC-SIGNAL-SAFE]`. Returns `1` if handled, `0` to chain to previous handler.
pub type XeCppFaultHandler = extern "C" fn(
    sig: i32,
    fault_addr: *mut c_void,
    ucontext: *mut c_void,
    is_write_out: *mut u8,
) -> i32;

/// Lock-free registration table read inside the async-signal-safe fault trampoline.
pub struct TrampolineState {
    installed: AtomicBool,
    guest_base: AtomicUsize,
    guest_len: AtomicUsize,
    cpp_handler: AtomicPtr<c_void>,
    writewatch_handle: AtomicUsize,
}

impl TrampolineState {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            installed: AtomicBool::new(false),
            guest_base: AtomicUsize::new(0),
            guest_len: AtomicUsize::new(0),
            cpp_handler: AtomicPtr::new(ptr::null_mut()),
            writewatch_handle: AtomicUsize::new(0),
        }
    }

    /// Registers guest address range and C++ fault handler atomically.
    pub fn install(
        &self,
        guest_base: usize,
        guest_len: usize,
        cpp_handler: XeCppFaultHandler,
    ) -> i32 {
        if guest_len == 0 || guest_base.checked_add(guest_len).is_none() {
            return STATUS_INVALID_ARG;
        }
        if self
            .installed
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return STATUS_ALREADY_INITIALIZED;
        }
        self.guest_base.store(guest_base, Ordering::Relaxed);
        self.guest_len.store(guest_len, Ordering::Relaxed);
        self.cpp_handler
            .store(cpp_handler as *mut c_void, Ordering::Release);
        STATUS_OK
    }

    /// Associates a `writewatch_tracker` handle with the trampoline (0 disables write-watch routing).
    pub fn set_writewatch_handle(&self, handle: usize) {
        self.writewatch_handle.store(handle, Ordering::Release);
    }

    /// Clears registration state on clean shutdown.
    pub fn uninstall(&self) -> i32 {
        if self
            .installed
            .compare_exchange(true, false, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return STATUS_NOT_INITIALIZED;
        }
        self.cpp_handler.store(ptr::null_mut(), Ordering::Release);
        self.guest_base.store(0, Ordering::Relaxed);
        self.guest_len.store(0, Ordering::Relaxed);
        self.writewatch_handle.store(0, Ordering::Release);
        STATUS_OK
    }

    /// Async-signal-safe dispatch helper: checks guest bounds, invokes C++ ESR handler, and
    /// routes write faults to `writewatch_tracker`. Returns `true` if fault was handled.
    #[must_use]
    pub fn dispatch_fault(&self, sig: i32, fault_addr: *mut c_void, ucontext: *mut c_void) -> bool {
        if !self.installed.load(Ordering::Acquire) {
            return false;
        }
        let handler_ptr = self.cpp_handler.load(Ordering::Acquire);
        if handler_ptr.is_null() {
            return false;
        }
        let base = self.guest_base.load(Ordering::Relaxed);
        let len = self.guest_len.load(Ordering::Relaxed);
        let addr = fault_addr as usize;
        if addr < base || addr >= base.saturating_add(len) {
            return false;
        }
        let handler: XeCppFaultHandler =
            // SAFETY: handler_ptr was stored from a valid XeCppFaultHandler function pointer in install().
            unsafe { core::mem::transmute::<*mut c_void, XeCppFaultHandler>(handler_ptr) };
        let mut is_write: u8 = 0;
        let was_handled = handler(sig, fault_addr, ucontext, &raw mut is_write);
        if was_handled != 0 && is_write != 0 {
            let ww = self.writewatch_handle.load(Ordering::Acquire);
            if ww != 0 {
                let offset = (addr - base) as u64;
                let _ = writewatch_tracker::xe_ww_mark_dirty(ww, offset);
            }
        }
        was_handled != 0
    }
}

impl Default for TrampolineState {
    fn default() -> Self {
        Self::new()
    }
}

static GLOBAL_TRAMPOLINE: TrampolineState = TrampolineState::new();

/// Computes the page-aligned alternate signal stack size (>= 64 KiB).
#[must_use]
pub fn altstack_size_bytes() -> usize {
    let ps = page_size::host_page_size();
    page_size::align_up_with(MIN_ALTSTACK_BYTES, ps).unwrap_or(MIN_ALTSTACK_BYTES)
}

/// Reference Android Bionic LP64 `struct sigaction` layout (`<bits/signal_types.h>`).
/// Exposed for compile-time ABI verification on both host and Android targets (`CR-B1`).
#[repr(C)]
#[derive(Clone, Copy)]
#[allow(clippy::struct_field_names)]
pub struct BionicLp64SigAction {
    pub sa_flags: core::ffi::c_int,
    pub sa_sigaction: usize,
    pub sa_mask: u64,
    pub sa_restorer: usize,
}

const _: () = assert!(core::mem::size_of::<BionicLp64SigAction>() == 32);
const _: () = assert!(core::mem::offset_of!(BionicLp64SigAction, sa_flags) == 0);
const _: () = assert!(core::mem::offset_of!(BionicLp64SigAction, sa_sigaction) == 8);
const _: () = assert!(core::mem::offset_of!(BionicLp64SigAction, sa_mask) == 16);
const _: () = assert!(core::mem::offset_of!(BionicLp64SigAction, sa_restorer) == 24);

/// Reference Linux glibc LP64 `struct sigaction` layout (`<bits/sigaction.h>`).
#[repr(C)]
#[derive(Clone, Copy)]
#[allow(clippy::struct_field_names)]
pub struct GlibcLp64SigAction {
    pub sa_sigaction: usize,
    pub sa_mask: [u64; 16],
    pub sa_flags: core::ffi::c_int,
    pub sa_restorer: usize,
}

const _: () = assert!(core::mem::size_of::<GlibcLp64SigAction>() == 152);
const _: () = assert!(core::mem::offset_of!(GlibcLp64SigAction, sa_sigaction) == 0);
const _: () = assert!(core::mem::offset_of!(GlibcLp64SigAction, sa_mask) == 8);
const _: () = assert!(core::mem::offset_of!(GlibcLp64SigAction, sa_flags) == 136);
const _: () = assert!(core::mem::offset_of!(GlibcLp64SigAction, sa_restorer) == 144);

#[cfg(any(target_os = "linux", target_os = "android"))]
mod unix_sig {
    use super::{altstack_size_bytes, GLOBAL_TRAMPOLINE, STATUS_IO_ERROR, STATUS_OK};
    use core::ffi::{c_int, c_void};
    use core::ptr;
    use std::cell::RefCell;

    const SIGSEGV: c_int = 11;
    const SIGBUS: c_int = 7;
    const SA_SIGINFO: c_int = 0x0000_0004;
    const SA_ONSTACK: c_int = 0x0800_0000;
    const SS_DISABLE: c_int = 2;

    #[repr(C)]
    #[derive(Clone, Copy)]
    #[allow(clippy::struct_field_names)]
    struct StackT {
        ss_sp: *mut c_void,
        ss_flags: c_int,
        ss_size: usize,
    }

    #[cfg(all(target_os = "android", target_pointer_width = "64"))]
    type SigAction = super::BionicLp64SigAction;

    #[cfg(all(
        target_os = "linux",
        not(target_os = "android"),
        target_pointer_width = "64"
    ))]
    type SigAction = super::GlibcLp64SigAction;

    #[cfg(all(target_os = "android", target_pointer_width = "64"))]
    const fn empty_sigaction() -> SigAction {
        SigAction {
            sa_flags: 0,
            sa_sigaction: 0,
            sa_mask: 0,
            sa_restorer: 0,
        }
    }

    #[cfg(all(
        target_os = "linux",
        not(target_os = "android"),
        target_pointer_width = "64"
    ))]
    const fn empty_sigaction() -> SigAction {
        SigAction {
            sa_sigaction: 0,
            sa_mask: [0; 16],
            sa_flags: 0,
            sa_restorer: 0,
        }
    }

    #[cfg(all(target_os = "android", target_pointer_width = "64"))]
    fn make_sigaction(handler: usize, flags: c_int) -> SigAction {
        SigAction {
            sa_flags: flags,
            sa_sigaction: handler,
            sa_mask: 0,
            sa_restorer: 0,
        }
    }

    #[cfg(all(
        target_os = "linux",
        not(target_os = "android"),
        target_pointer_width = "64"
    ))]
    fn make_sigaction(handler: usize, flags: c_int) -> SigAction {
        SigAction {
            sa_sigaction: handler,
            sa_mask: [0; 16],
            sa_flags: flags,
            sa_restorer: 0,
        }
    }

    #[repr(C)]
    struct SigInfoPrefix {
        si_signo: c_int,
        si_errno: c_int,
        si_code: c_int,
        _pad: c_int,
        si_addr: *mut c_void,
    }

    extern "C" {
        fn sigaltstack(ss: *const StackT, old_ss: *mut StackT) -> c_int;
        fn sigaction(signum: c_int, act: *const SigAction, oldact: *mut SigAction) -> c_int;
        fn raise(sig: c_int) -> c_int;
    }

    /// Guard that disables the thread's alternate signal stack before freeing its backing buffer (`CR-m3`).
    struct AltStackGuard {
        _buf: Box<[u8]>,
    }

    impl Drop for AltStackGuard {
        fn drop(&mut self) {
            let disable = StackT {
                ss_sp: ptr::null_mut(),
                ss_flags: SS_DISABLE,
                ss_size: 0,
            };
            // SAFETY: Disabling sigaltstack before _buf is dropped avoids a dangling altstack pointer during TLS teardown.
            unsafe {
                let _ = sigaltstack(&raw const disable, ptr::null_mut());
            }
        }
    }

    thread_local! {
        static THREAD_ALTSTACK: RefCell<Option<AltStackGuard>> = const { RefCell::new(None) };
    }

    static mut PREV_SIGSEGV: SigAction = empty_sigaction();
    static mut PREV_SIGBUS: SigAction = empty_sigaction();

    extern "C" fn signal_trampoline(sig: c_int, info: *mut c_void, ucontext: *mut c_void) {
        let fault_addr = if info.is_null() {
            ptr::null_mut()
        } else {
            // SAFETY: Kernel provides a valid siginfo_t whose Linux/Android prefix holds si_addr.
            unsafe { (*info.cast::<SigInfoPrefix>()).si_addr }
        };
        if GLOBAL_TRAMPOLINE.dispatch_fault(sig, fault_addr, ucontext) {
            return;
        }
        // Unhandled fault: restore previous handler and re-raise.
        let prev = if sig == SIGBUS {
            &raw const PREV_SIGBUS
        } else {
            &raw const PREV_SIGSEGV
        };
        // SAFETY: sigaction and raise are POSIX async-signal-safe functions.
        unsafe {
            sigaction(sig, prev, ptr::null_mut());
            raise(sig);
        }
    }

    pub fn install_thread_altstack() -> i32 {
        let size = altstack_size_bytes();
        THREAD_ALTSTACK.with(|cell| {
            let mut slot = cell.borrow_mut();
            if slot.is_some() {
                return STATUS_OK;
            }
            let mut buf = vec![0u8; size].into_boxed_slice();
            let ss = StackT {
                ss_sp: buf.as_mut_ptr().cast::<c_void>(),
                ss_flags: 0,
                ss_size: size,
            };
            // SAFETY: buf remains pinned in thread-local AltStackGuard until SS_DISABLE is called on thread teardown.
            let rc = unsafe { sigaltstack(&raw const ss, ptr::null_mut()) };
            if rc != 0 {
                return STATUS_IO_ERROR;
            }
            *slot = Some(AltStackGuard { _buf: buf });
            STATUS_OK
        })
    }

    pub fn install_os_handlers() -> i32 {
        let act = make_sigaction(
            signal_trampoline as *const () as usize,
            SA_SIGINFO | SA_ONSTACK,
        );
        // SAFETY: Installing signal_trampoline while saving prior handlers in PREV_SIGSEGV/PREV_SIGBUS.
        let rc1 = unsafe { sigaction(SIGSEGV, &raw const act, &raw mut PREV_SIGSEGV) };
        // SAFETY: Installing signal_trampoline for SIGBUS while saving prior handler.
        let rc2 = unsafe { sigaction(SIGBUS, &raw const act, &raw mut PREV_SIGBUS) };
        if rc1 == 0 && rc2 == 0 {
            STATUS_OK
        } else {
            STATUS_IO_ERROR
        }
    }

    pub fn uninstall_os_handlers() -> i32 {
        // SAFETY: Restoring prior signal handlers saved during install_os_handlers().
        let rc1 = unsafe { sigaction(SIGSEGV, &raw const PREV_SIGSEGV, ptr::null_mut()) };
        // SAFETY: Restoring prior SIGBUS handler saved during install_os_handlers().
        let rc2 = unsafe { sigaction(SIGBUS, &raw const PREV_SIGBUS, ptr::null_mut()) };
        if rc1 == 0 && rc2 == 0 {
            STATUS_OK
        } else {
            STATUS_IO_ERROR
        }
    }
}

/// FFI export: installs a >= 64 KiB page-aligned `sigaltstack` on the calling thread.
#[no_mangle]
pub extern "C" fn xe_exc_install_thread_altstack() -> i32 {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        unix_sig::install_thread_altstack()
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    {
        STATUS_OK
    }
}

/// FFI export: installs the `SIGSEGV`/`SIGBUS` trampoline wrapping `cpp_handler`.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_exc_install_trampoline(
    guest_base: usize,
    guest_len: usize,
    cpp_handler: XeCppFaultHandler,
) -> i32 {
    let rc = GLOBAL_TRAMPOLINE.install(guest_base, guest_len, cpp_handler);
    if rc != STATUS_OK {
        return rc;
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        let os_rc = unix_sig::install_os_handlers();
        if os_rc != STATUS_OK {
            let _ = GLOBAL_TRAMPOLINE.uninstall();
            return os_rc;
        }
    }
    STATUS_OK
}

/// FFI export: binds a `writewatch_tracker` handle to the installed exception trampoline.
#[no_mangle]
pub extern "C" fn xe_exc_bind_writewatch(writewatch_handle: usize) -> i32 {
    GLOBAL_TRAMPOLINE.set_writewatch_handle(writewatch_handle);
    STATUS_OK
}

/// FFI export: restores prior signal handlers on clean shutdown.
#[no_mangle]
pub extern "C" fn xe_exc_uninstall_trampoline() -> i32 {
    let rc = GLOBAL_TRAMPOLINE.uninstall();
    if rc != STATUS_OK {
        return rc;
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        unix_sig::uninstall_os_handlers()
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    {
        STATUS_OK
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::AtomicUsize;

    static CALL_COUNT: AtomicUsize = AtomicUsize::new(0);

    extern "C" fn mock_write_fault_handler(
        _sig: i32,
        _fault_addr: *mut c_void,
        _ucontext: *mut c_void,
        is_write_out: *mut u8,
    ) -> i32 {
        CALL_COUNT.fetch_add(1, Ordering::Relaxed);
        if !is_write_out.is_null() {
            // SAFETY: is_write_out points to a valid local u8 in dispatch_fault.
            unsafe {
                *is_write_out = 1;
            }
        }
        1
    }

    #[test]
    fn altstack_is_page_aligned_and_at_least_64k() {
        let sz = altstack_size_bytes();
        assert!(sz >= MIN_ALTSTACK_BYTES);
        assert_eq!(sz % page_size::host_page_size(), 0);
    }

    #[test]
    fn lock_free_trampoline_dispatch_and_writewatch_routing_miri_safe() {
        let state = TrampolineState::new();
        let ps = page_size::host_page_size();
        let mut ww_handle = 0usize;
        assert_eq!(
            writewatch_tracker::xe_ww_create((ps as u64) * 16, &raw mut ww_handle),
            STATUS_OK
        );

        let base = 0x1000_0000usize;
        let len = ps * 16;
        assert_eq!(
            state.install(base, len, mock_write_fault_handler),
            STATUS_OK
        );
        assert_eq!(
            state.install(base, len, mock_write_fault_handler),
            STATUS_ALREADY_INITIALIZED
        );
        state.set_writewatch_handle(ww_handle);

        // Out-of-range fault must not invoke handler.
        assert!(!state.dispatch_fault(
            11,
            core::ptr::without_provenance_mut(base - 16),
            core::ptr::null_mut()
        ));
        // In-range fault invokes handler and marks dirty page in writewatch_tracker.
        let fault_ptr = core::ptr::without_provenance_mut(base + ps * 3 + 42);
        assert!(state.dispatch_fault(11, fault_ptr, core::ptr::null_mut()));

        let mut ranges = [writewatch_tracker::XeDirtyRange::default(); 4];
        let mut count = 0usize;
        assert_eq!(
            writewatch_tracker::xe_ww_drain_ranges(
                ww_handle,
                ranges.as_mut_ptr(),
                ranges.len(),
                &raw mut count,
            ),
            STATUS_OK
        );
        assert_eq!(count, 1);
        assert_eq!(ranges[0].guest_offset, (ps as u64) * 3);
        assert_eq!(ranges[0].length_bytes, ps as u64);

        assert_eq!(state.uninstall(), STATUS_OK);
        assert_eq!(state.uninstall(), STATUS_NOT_INITIALIZED);
        assert_eq!(writewatch_tracker::xe_ww_destroy(ww_handle), STATUS_OK);
    }

    #[test]
    fn sigaction_abi_layouts_match_bionic_lp64_and_glibc_lp64() {
        assert_eq!(core::mem::size_of::<BionicLp64SigAction>(), 32);
        assert_eq!(core::mem::offset_of!(BionicLp64SigAction, sa_flags), 0);
        assert_eq!(core::mem::offset_of!(BionicLp64SigAction, sa_sigaction), 8);
        assert_eq!(core::mem::offset_of!(BionicLp64SigAction, sa_mask), 16);
        assert_eq!(core::mem::offset_of!(BionicLp64SigAction, sa_restorer), 24);

        assert_eq!(core::mem::size_of::<GlibcLp64SigAction>(), 152);
        assert_eq!(core::mem::offset_of!(GlibcLp64SigAction, sa_sigaction), 0);
        assert_eq!(core::mem::offset_of!(GlibcLp64SigAction, sa_mask), 8);
        assert_eq!(core::mem::offset_of!(GlibcLp64SigAction, sa_flags), 136);
        assert_eq!(core::mem::offset_of!(GlibcLp64SigAction, sa_restorer), 144);
    }
}
