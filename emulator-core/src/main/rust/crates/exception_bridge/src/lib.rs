//! `SIGSEGV`/`SIGBUS` trampoline that routes write faults inside one guest range to a
//! `writewatch_tracker` bitmap and chains every other fault to the previous handler.
//!
//! **Never install it alongside upstream.** In the shipped host, upstream's
//! `exception_handler_posix.cc` owns `SIGSEGV`, `SIGBUS`, `SIGILL` and `SIGTRAP` (ADR-0011), so
//! `xe_exc_install_trampoline` must not be called in a process where the Xenia core is linked.
//! Nothing calls these exports today; they are covered by host tests only.
#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use core::ffi::c_void;
use core::ptr;
use core::sync::atomic::{fence, AtomicBool, AtomicPtr, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

#[cfg(all(test, feature = "alloc_guard"))]
#[global_allocator]
static ALLOC_GUARD: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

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

/// Registration table. `install`, `bind_writewatch` and `uninstall` (and the OS `sigaction`
/// steps they run) are serialised by `control`. The fault path takes no lock: it reads the
/// atomics as a seqlock snapshot over `epoch`, which install/uninstall make odd while they
/// rewrite the range, so it never combines fields from two registrations.
pub struct TrampolineState {
    control: Mutex<()>,
    epoch: AtomicUsize,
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
            control: Mutex::new(()),
            epoch: AtomicUsize::new(0),
            installed: AtomicBool::new(false),
            guest_base: AtomicUsize::new(0),
            guest_len: AtomicUsize::new(0),
            cpp_handler: AtomicPtr::new(ptr::null_mut()),
            writewatch_handle: AtomicUsize::new(0),
        }
    }

    fn lock_control(&self) -> MutexGuard<'_, ()> {
        self.control.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begin_write(&self) {
        self.epoch.fetch_add(1, Ordering::Relaxed);
        fence(Ordering::Release);
    }

    fn end_write(&self) {
        self.epoch.fetch_add(1, Ordering::Release);
    }

    /// Registers the guest address range and C++ fault handler. Any earlier write-watch binding
    /// is cleared: a binding is only valid for the range it was checked against.
    pub fn install(
        &self,
        guest_base: usize,
        guest_len: usize,
        cpp_handler: XeCppFaultHandler,
    ) -> i32 {
        self.install_with(guest_base, guest_len, cpp_handler, || STATUS_OK)
    }

    /// `install`, running `os_install` under the control lock before the range is published.
    /// If `os_install` fails nothing is published and its status is returned.
    pub fn install_with(
        &self,
        guest_base: usize,
        guest_len: usize,
        cpp_handler: XeCppFaultHandler,
        os_install: impl FnOnce() -> i32,
    ) -> i32 {
        if guest_len == 0 || guest_base.checked_add(guest_len).is_none() {
            return STATUS_INVALID_ARG;
        }
        let _control = self.lock_control();
        if self.installed.load(Ordering::Acquire) {
            return STATUS_ALREADY_INITIALIZED;
        }
        let os_rc = os_install();
        if os_rc != STATUS_OK {
            return os_rc;
        }
        self.begin_write();
        self.writewatch_handle.store(0, Ordering::Relaxed);
        self.guest_base.store(guest_base, Ordering::Relaxed);
        self.guest_len.store(guest_len, Ordering::Relaxed);
        self.cpp_handler
            .store(cpp_handler as *mut c_void, Ordering::Relaxed);
        self.installed.store(true, Ordering::Relaxed);
        self.end_write();
        STATUS_OK
    }

    /// Binds a `writewatch_tracker` handle to the trampoline; `0` unbinds. A non-zero handle needs
    /// an installed trampoline (`STATUS_NOT_INITIALIZED`) and a live bitmap covering at least
    /// `guest_len` bytes (`STATUS_INVALID_ARG`). Write faults are marked at `fault_addr - guest_base`,
    /// so equal coverage means the bitmap spans the whole `[guest_base, guest_base + guest_len)`.
    pub fn bind_writewatch(&self, handle: usize) -> i32 {
        let _control = self.lock_control();
        if handle == 0 {
            self.writewatch_handle.store(0, Ordering::Release);
            return STATUS_OK;
        }
        if !self.installed.load(Ordering::Acquire) {
            return STATUS_NOT_INITIALIZED;
        }
        let Ok(guest_len) = u64::try_from(self.guest_len.load(Ordering::Relaxed)) else {
            return STATUS_INVALID_ARG;
        };
        match writewatch_tracker::handle_covered_bytes(handle) {
            Some(covered) if covered >= guest_len => {
                self.writewatch_handle.store(handle, Ordering::Release);
                STATUS_OK
            }
            _ => STATUS_INVALID_ARG,
        }
    }

    /// Clears registration state on clean shutdown.
    pub fn uninstall(&self) -> i32 {
        self.uninstall_with(|| STATUS_OK)
    }

    /// `uninstall`, then `os_uninstall` under the same control lock; returns its status.
    pub fn uninstall_with(&self, os_uninstall: impl FnOnce() -> i32) -> i32 {
        let _control = self.lock_control();
        if !self.installed.load(Ordering::Acquire) {
            return STATUS_NOT_INITIALIZED;
        }
        self.begin_write();
        self.installed.store(false, Ordering::Relaxed);
        self.cpp_handler.store(ptr::null_mut(), Ordering::Relaxed);
        self.guest_len.store(0, Ordering::Relaxed);
        self.guest_base.store(0, Ordering::Relaxed);
        self.writewatch_handle.store(0, Ordering::Relaxed);
        self.end_write();
        os_uninstall()
    }

    /// Async-signal-safe dispatch helper: checks guest bounds, invokes C++ ESR handler, and
    /// routes write faults to `writewatch_tracker`. Returns `true` if fault was handled. A fault
    /// that races an install or uninstall is reported unhandled and chains to the previous handler.
    #[must_use]
    pub fn dispatch_fault(&self, sig: i32, fault_addr: *mut c_void, ucontext: *mut c_void) -> bool {
        let epoch = self.epoch.load(Ordering::Acquire);
        if epoch & 1 != 0 {
            return false;
        }
        let installed = self.installed.load(Ordering::Relaxed);
        let handler_ptr = self.cpp_handler.load(Ordering::Relaxed);
        let base = self.guest_base.load(Ordering::Relaxed);
        let len = self.guest_len.load(Ordering::Relaxed);
        let ww = self.writewatch_handle.load(Ordering::Relaxed);
        fence(Ordering::Acquire);
        if self.epoch.load(Ordering::Relaxed) != epoch || !installed || handler_ptr.is_null() {
            return false;
        }
        let addr = fault_addr as usize;
        if addr < base || addr >= base.saturating_add(len) {
            return false;
        }
        let handler: XeCppFaultHandler =
            // SAFETY: handler_ptr was stored from a valid XeCppFaultHandler function pointer in install().
            unsafe { core::mem::transmute::<*mut c_void, XeCppFaultHandler>(handler_ptr) };
        let mut is_write: u8 = 0;
        let was_handled = handler(sig, fault_addr, ucontext, &raw mut is_write);
        if was_handled != 0 && is_write != 0 && ww != 0 {
            let offset = (addr - base) as u64;
            let _ = writewatch_tracker::xe_ww_mark_dirty(ww, offset);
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

/// `SA_SIGINFO`, `SIG_DFL` and `SIG_IGN` as Linux and Android define them.
#[cfg(any(test, target_os = "linux", target_os = "android"))]
const SA_SIGINFO: core::ffi::c_int = 0x0000_0004;
#[cfg(any(test, target_os = "linux", target_os = "android"))]
const SIG_DFL: usize = 0;
#[cfg(any(test, target_os = "linux", target_os = "android"))]
const SIG_IGN: usize = 1;

/// What the trampoline does with a fault it did not handle, given the action that was installed
/// before it.
///
/// Only the previous handler and `SA_SIGINFO` are honoured. The previous `sa_mask`, `SA_NODEFER`
/// and `SA_RESETHAND` are not: the chained handler runs with this trampoline's mask (the faulting
/// signal blocked) and stays installed.
#[cfg(any(test, target_os = "linux", target_os = "android"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChainAction {
    Ignore,
    ResetDefaultAndRaise,
    CallSigaction(usize),
    CallHandler(usize),
}

/// `synchronous` is true for a kernel-generated fault (`si_code > 0`). Returning from one
/// re-executes the faulting instruction, so a previous `SIG_IGN` is only honoured for a signal
/// sent by `kill`/`tgkill`/`sigqueue` and otherwise gets the default action.
#[cfg(any(test, target_os = "linux", target_os = "android"))]
const fn chain_action(
    prev_handler: usize,
    prev_flags: core::ffi::c_int,
    synchronous: bool,
) -> ChainAction {
    if prev_handler == SIG_IGN && !synchronous {
        ChainAction::Ignore
    } else if prev_handler == SIG_DFL || prev_handler == SIG_IGN {
        ChainAction::ResetDefaultAndRaise
    } else if prev_flags & SA_SIGINFO != 0 {
        ChainAction::CallSigaction(prev_handler)
    } else {
        ChainAction::CallHandler(prev_handler)
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
mod unix_sig {
    use super::{
        altstack_size_bytes, chain_action, ChainAction, GLOBAL_TRAMPOLINE, SA_SIGINFO, SIG_DFL,
        STATUS_IO_ERROR, STATUS_OK,
    };
    use core::ffi::{c_int, c_void};
    use core::ptr;
    use core::sync::atomic::{AtomicI32, AtomicUsize, Ordering};
    use std::cell::RefCell;
    use std::sync::{Mutex, PoisonError};

    const SIGSEGV: c_int = 11;
    const SIGBUS: c_int = 7;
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
        // The initializer is already `const`; clippy 1.94 still reports it through the macro expansion.
        #[allow(clippy::missing_const_for_thread_local)]
        static THREAD_ALTSTACK: RefCell<Option<AltStackGuard>> = const { RefCell::new(None) };
    }

    /// Full previous actions, restored by `uninstall_os_handlers`. Never touched by the handler.
    struct SavedActions {
        segv: SigAction,
        bus: SigAction,
    }

    static SAVED: Mutex<SavedActions> = Mutex::new(SavedActions {
        segv: empty_sigaction(),
        bus: empty_sigaction(),
    });

    /// The fields of a previous action the handler chains with, published before the
    /// trampoline is installed and left unchanged while it is.
    struct PrevAction {
        handler: AtomicUsize,
        flags: AtomicI32,
    }

    impl PrevAction {
        const fn new() -> Self {
            Self {
                handler: AtomicUsize::new(0),
                flags: AtomicI32::new(0),
            }
        }

        fn publish(&self, action: &SigAction) {
            self.flags.store(action.sa_flags, Ordering::Relaxed);
            self.handler.store(action.sa_sigaction, Ordering::Release);
        }

        fn load(&self) -> (usize, c_int) {
            let handler = self.handler.load(Ordering::Acquire);
            (handler, self.flags.load(Ordering::Relaxed))
        }
    }

    static PREV_SIGSEGV: PrevAction = PrevAction::new();
    static PREV_SIGBUS: PrevAction = PrevAction::new();

    extern "C" fn signal_trampoline(sig: c_int, info: *mut c_void, ucontext: *mut c_void) {
        let (fault_addr, synchronous) = if info.is_null() {
            (ptr::null_mut(), true)
        } else {
            // SAFETY: Kernel provides a valid siginfo_t whose Linux/Android prefix holds si_code and si_addr.
            let prefix = unsafe { &*info.cast::<SigInfoPrefix>() };
            (prefix.si_addr, prefix.si_code > 0)
        };
        if GLOBAL_TRAMPOLINE.dispatch_fault(sig, fault_addr, ucontext) {
            return;
        }
        // Unhandled fault: chain to the handler saved at install time without uninstalling ours.
        let (prev_handler, prev_flags) = if sig == SIGBUS {
            PREV_SIGBUS.load()
        } else {
            PREV_SIGSEGV.load()
        };
        match chain_action(prev_handler, prev_flags, synchronous) {
            ChainAction::Ignore => {}
            ChainAction::ResetDefaultAndRaise => {
                let default = make_sigaction(SIG_DFL, 0);
                // SAFETY: sigaction and raise are async-signal-safe; the signal stays blocked until this handler returns, then the default action runs.
                unsafe {
                    sigaction(sig, &raw const default, ptr::null_mut());
                    raise(sig);
                }
            }
            ChainAction::CallSigaction(addr) => {
                // SAFETY: the previous action had SA_SIGINFO set, so `addr` is its three-argument handler, called with the kernel's own arguments.
                let handler = unsafe {
                    core::mem::transmute::<usize, extern "C" fn(c_int, *mut c_void, *mut c_void)>(
                        addr,
                    )
                };
                handler(sig, info, ucontext);
            }
            ChainAction::CallHandler(addr) => {
                // SAFETY: the previous action had no SA_SIGINFO and was neither SIG_DFL nor SIG_IGN, so `addr` is a one-argument handler.
                let handler = unsafe { core::mem::transmute::<usize, extern "C" fn(c_int)>(addr) };
                handler(sig);
            }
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

    /// Saves and publishes both previous actions, then installs the trampoline for `SIGSEGV` and
    /// `SIGBUS`. If `SIGBUS` fails, `SIGSEGV` is restored. Run under the trampoline control lock.
    pub fn install_os_handlers() -> i32 {
        let mut saved = SAVED.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut old_segv, mut old_bus) = (empty_sigaction(), empty_sigaction());
        // SAFETY: a null `act` only queries; `old_segv`/`old_bus` are valid, writable locals.
        let queried = unsafe {
            sigaction(SIGSEGV, ptr::null(), &raw mut old_segv) == 0
                && sigaction(SIGBUS, ptr::null(), &raw mut old_bus) == 0
        };
        if !queried {
            return STATUS_IO_ERROR;
        }
        // Still ours after a failed restore: keep chaining to the action saved before it.
        let trampoline = signal_trampoline as *const () as usize;
        if old_segv.sa_sigaction == trampoline {
            old_segv = saved.segv;
        }
        if old_bus.sa_sigaction == trampoline {
            old_bus = saved.bus;
        }
        PREV_SIGSEGV.publish(&old_segv);
        PREV_SIGBUS.publish(&old_bus);
        saved.segv = old_segv;
        saved.bus = old_bus;

        let act = make_sigaction(trampoline, SA_SIGINFO | SA_ONSTACK);
        // SAFETY: `act` is a valid action whose handler is `signal_trampoline`; the previous action is already published.
        if unsafe { sigaction(SIGSEGV, &raw const act, ptr::null_mut()) } != 0 {
            return STATUS_IO_ERROR;
        }
        // SAFETY: as above, for SIGBUS.
        if unsafe { sigaction(SIGBUS, &raw const act, ptr::null_mut()) } != 0 {
            // SAFETY: `saved.segv` is the action the kernel returned for SIGSEGV above.
            let _ = unsafe { sigaction(SIGSEGV, &raw const saved.segv, ptr::null_mut()) };
            return STATUS_IO_ERROR;
        }
        STATUS_OK
    }

    /// Restores the actions saved by `install_os_handlers`. Run under the trampoline control lock.
    pub fn uninstall_os_handlers() -> i32 {
        let saved = SAVED.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: both saved actions are ones the kernel returned from `sigaction` at install time.
        let (rc1, rc2) = unsafe {
            (
                sigaction(SIGSEGV, &raw const saved.segv, ptr::null_mut()),
                sigaction(SIGBUS, &raw const saved.bus, ptr::null_mut()),
            )
        };
        if rc1 == 0 && rc2 == 0 {
            STATUS_OK
        } else {
            STATUS_IO_ERROR
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn current(sig: c_int) -> SigAction {
            let mut out = empty_sigaction();
            // SAFETY: a null `act` only queries into the valid local `out`.
            assert_eq!(unsafe { sigaction(sig, ptr::null(), &raw mut out) }, 0);
            out
        }

        extern "C" fn never_called(
            _sig: i32,
            _addr: *mut c_void,
            _uc: *mut c_void,
            _w: *mut u8,
        ) -> i32 {
            0
        }

        #[test]
        #[cfg_attr(miri, ignore = "sigaction is not modelled by Miri")]
        fn os_install_saves_previous_actions_and_uninstall_restores_them() {
            let (segv, bus) = (current(SIGSEGV), current(SIGBUS));
            for _ in 0..2 {
                assert_eq!(
                    crate::xe_exc_install_trampoline(0x4000_0000, 1 << 16, never_called),
                    STATUS_OK
                );
                let trampoline = signal_trampoline as *const () as usize;
                assert_eq!(current(SIGSEGV).sa_sigaction, trampoline);
                assert_eq!(current(SIGBUS).sa_sigaction, trampoline);
                assert_eq!(PREV_SIGSEGV.load(), (segv.sa_sigaction, segv.sa_flags));
                assert_eq!(PREV_SIGBUS.load(), (bus.sa_sigaction, bus.sa_flags));
                assert_eq!(crate::xe_exc_uninstall_trampoline(), STATUS_OK);
                assert_eq!(current(SIGSEGV).sa_sigaction, segv.sa_sigaction);
                assert_eq!(current(SIGBUS).sa_sigaction, bus.sa_sigaction);
            }
            assert_eq!(
                crate::xe_exc_uninstall_trampoline(),
                crate::STATUS_NOT_INITIALIZED
            );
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
    #[cfg(any(target_os = "linux", target_os = "android"))]
    let os_install = unix_sig::install_os_handlers;
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    let os_install = || STATUS_OK;
    GLOBAL_TRAMPOLINE.install_with(guest_base, guest_len, cpp_handler, os_install)
}

/// FFI export: binds a `writewatch_tracker` handle to the installed exception trampoline
/// (`0` unbinds); see [`TrampolineState::bind_writewatch`].
#[no_mangle]
pub extern "C" fn xe_exc_bind_writewatch(writewatch_handle: usize) -> i32 {
    GLOBAL_TRAMPOLINE.bind_writewatch(writewatch_handle)
}

/// FFI export: restores prior signal handlers on clean shutdown.
#[no_mangle]
pub extern "C" fn xe_exc_uninstall_trampoline() -> i32 {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    let os_uninstall = unix_sig::uninstall_os_handlers;
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    let os_uninstall = || STATUS_OK;
    GLOBAL_TRAMPOLINE.uninstall_with(os_uninstall)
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
        assert_eq!(state.bind_writewatch(ww_handle), STATUS_OK);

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
    fn bind_writewatch_requires_installed_trampoline_and_full_coverage() {
        let state = TrampolineState::new();
        let ps = page_size::host_page_size();
        let (mut small, mut exact) = (0usize, 0usize);
        assert_eq!(
            writewatch_tracker::xe_ww_create((ps as u64) * 15, &raw mut small),
            STATUS_OK
        );
        assert_eq!(
            writewatch_tracker::xe_ww_create((ps as u64) * 16, &raw mut exact),
            STATUS_OK
        );

        assert_eq!(state.bind_writewatch(exact), STATUS_NOT_INITIALIZED);
        assert_eq!(state.bind_writewatch(0), STATUS_OK);
        assert_eq!(
            state.install(0x1000_0000, ps * 16, mock_write_fault_handler),
            STATUS_OK
        );
        assert_eq!(state.bind_writewatch(small), STATUS_INVALID_ARG);
        assert_eq!(state.bind_writewatch(usize::MAX), STATUS_INVALID_ARG);
        assert_eq!(state.writewatch_handle.load(Ordering::Acquire), 0);
        assert_eq!(state.bind_writewatch(exact), STATUS_OK);
        assert_eq!(state.writewatch_handle.load(Ordering::Acquire), exact);
        assert_eq!(state.bind_writewatch(0), STATUS_OK);
        assert_eq!(state.writewatch_handle.load(Ordering::Acquire), 0);

        assert_eq!(writewatch_tracker::xe_ww_destroy(exact), STATUS_OK);
        assert_eq!(state.bind_writewatch(exact), STATUS_INVALID_ARG);
        assert_eq!(state.uninstall(), STATUS_OK);
        assert_eq!(writewatch_tracker::xe_ww_destroy(small), STATUS_OK);
    }

    #[test]
    fn install_and_uninstall_clear_writewatch_binding() {
        let state = TrampolineState::new();
        let ps = page_size::host_page_size();
        let mut ww = 0usize;
        assert_eq!(
            writewatch_tracker::xe_ww_create((ps as u64) * 16, &raw mut ww),
            STATUS_OK
        );
        assert_eq!(
            state.install(0x1000_0000, ps * 16, mock_write_fault_handler),
            STATUS_OK
        );
        assert_eq!(state.bind_writewatch(ww), STATUS_OK);
        assert_eq!(state.uninstall(), STATUS_OK);
        assert_eq!(state.writewatch_handle.load(Ordering::Acquire), 0);
        assert_eq!(state.bind_writewatch(ww), STATUS_NOT_INITIALIZED);

        // A wider range must not inherit a binding checked against a narrower one.
        state.writewatch_handle.store(ww, Ordering::Release);
        assert_eq!(
            state.install(0x1000_0000, ps * 32, mock_write_fault_handler),
            STATUS_OK
        );
        assert_eq!(state.writewatch_handle.load(Ordering::Acquire), 0);
        assert_eq!(state.bind_writewatch(ww), STATUS_INVALID_ARG);
        assert_eq!(state.uninstall(), STATUS_OK);
        assert_eq!(writewatch_tracker::xe_ww_destroy(ww), STATUS_OK);
    }

    #[test]
    fn recreated_writewatch_handle_does_not_inherit_binding() {
        let state = TrampolineState::new();
        let ps = page_size::host_page_size();
        let mut old = 0usize;
        assert_eq!(
            writewatch_tracker::xe_ww_create((ps as u64) * 16, &raw mut old),
            STATUS_OK
        );
        assert_eq!(
            state.install(0x1000_0000, ps * 16, mock_write_fault_handler),
            STATUS_OK
        );
        assert_eq!(state.bind_writewatch(old), STATUS_OK);
        assert_eq!(writewatch_tracker::xe_ww_destroy(old), STATUS_OK);
        let mut new = 0usize;
        assert_eq!(
            writewatch_tracker::xe_ww_create(ps as u64, &raw mut new),
            STATUS_OK
        );
        assert_ne!(new, old);
        assert_eq!(writewatch_tracker::handle_covered_bytes(old), None);
        assert_eq!(
            writewatch_tracker::xe_ww_mark_dirty(old, 0),
            STATUS_INVALID_ARG
        );
        assert_eq!(state.uninstall(), STATUS_OK);
        assert_eq!(writewatch_tracker::xe_ww_destroy(new), STATUS_OK);
    }

    #[test]
    fn unhandled_faults_chain_to_the_previous_action_by_kind() {
        // A previous SIG_IGN cannot ignore a kernel fault: returning would re-fault forever.
        assert_eq!(
            chain_action(SIG_IGN, SA_SIGINFO, true),
            ChainAction::ResetDefaultAndRaise
        );
        assert_eq!(chain_action(SIG_IGN, 0, false), ChainAction::Ignore);
        assert_eq!(
            chain_action(SIG_DFL, 0, true),
            ChainAction::ResetDefaultAndRaise
        );
        assert_eq!(
            chain_action(SIG_DFL, 0, false),
            ChainAction::ResetDefaultAndRaise
        );
        assert_eq!(
            chain_action(0x7000_1000, SA_SIGINFO, true),
            ChainAction::CallSigaction(0x7000_1000)
        );
        assert_eq!(
            chain_action(0x7000_2000, 0, true),
            ChainAction::CallHandler(0x7000_2000)
        );
    }

    #[test]
    fn os_steps_run_under_the_control_lock_and_gate_publication() {
        let state = TrampolineState::new();
        let ps = page_size::host_page_size();
        let base = 0x3000_0000usize;
        let fault = core::ptr::without_provenance_mut(base + 8);

        assert_eq!(
            state.install_with(base, ps, mock_write_fault_handler, || STATUS_IO_ERROR),
            STATUS_IO_ERROR
        );
        assert!(!state.installed.load(Ordering::Acquire));
        assert!(!state.dispatch_fault(11, fault, core::ptr::null_mut()));

        let mut ran = false;
        assert_eq!(
            state.install_with(base, ps, mock_write_fault_handler, || {
                ran = true;
                STATUS_OK
            }),
            STATUS_OK
        );
        assert!(ran);
        assert!(state.dispatch_fault(11, fault, core::ptr::null_mut()));
        assert_eq!(
            state.install_with(base, ps, mock_write_fault_handler, || {
                unreachable!("not run while installed")
            }),
            STATUS_ALREADY_INITIALIZED
        );

        // A fault that lands mid-update (odd epoch) is reported unhandled.
        state.epoch.fetch_add(1, Ordering::AcqRel);
        assert!(!state.dispatch_fault(11, fault, core::ptr::null_mut()));
        state.epoch.fetch_add(1, Ordering::AcqRel);
        assert!(state.dispatch_fault(11, fault, core::ptr::null_mut()));

        assert_eq!(state.uninstall_with(|| STATUS_IO_ERROR), STATUS_IO_ERROR);
        assert!(!state.dispatch_fault(11, fault, core::ptr::null_mut()));
        assert_eq!(
            state.uninstall_with(|| unreachable!("not run when not installed")),
            STATUS_NOT_INITIALIZED
        );
    }

    #[cfg(feature = "alloc_guard")]
    #[test]
    fn fault_dispatch_does_not_allocate() {
        let state = TrampolineState::new();
        let ps = page_size::host_page_size();
        let mut ww = 0usize;
        assert_eq!(
            writewatch_tracker::xe_ww_create((ps as u64) * 4, &raw mut ww),
            STATUS_OK
        );
        let base = 0x2000_0000usize;
        assert_eq!(
            state.install(base, ps * 4, mock_write_fault_handler),
            STATUS_OK
        );
        assert_eq!(state.bind_writewatch(ww), STATUS_OK);
        let (inside, outside) = assert_no_alloc::assert_no_alloc(|| {
            let inside = state.dispatch_fault(
                11,
                core::ptr::without_provenance_mut(base + ps + 8),
                core::ptr::null_mut(),
            );
            let outside = state.dispatch_fault(
                11,
                core::ptr::without_provenance_mut(base + ps * 4),
                core::ptr::null_mut(),
            );
            (inside, outside)
        });
        assert!(inside);
        assert!(!outside);
        assert_eq!(state.uninstall(), STATUS_OK);
        assert_eq!(writewatch_tracker::xe_ww_destroy(ww), STATUS_OK);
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
