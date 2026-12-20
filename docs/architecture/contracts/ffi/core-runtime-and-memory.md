# FFI Contracts: Core Runtime & Memory Crates

Covers: **`xenia-android-runtime`**, **`page_size`**, **`exception_bridge`**, **`writewatch_tracker`**.

---

## 1. Crate: `xenia-android-runtime` (Facade & Lifecycle)
- **Bridge files:** `lifecycle_jni.cpp` (< 200 LOC), `surface_jni.cpp` (< 200 LOC).
- **Thread safety:** `[CONTROL-PLANE]` for `cxx::bridge`; `[LOCK-FREE]` for `xe_rt_on_frame_presented`.

```rust
#[cxx::bridge(namespace = "xe::android")]
mod ffi {
    enum FoldPosture { Cover = 0, UnfoldedFlat = 1, HalfOpenedFlex = 2 }

    struct RuntimeInitConfig {
        app_private_dir: String,
        cache_dir: String,
        active_driver_id: String,
        tu_debug_sysmem: bool,
        base_config_toml: String,
    }

    struct SurfaceUpdate {
        native_window_ptr: usize, // ANativeWindow* (borrowed for duration of surface)
        width_px: u32,
        height_px: u32,
        posture: FoldPosture,
        flex_split_enabled: bool,
    }

    extern "Rust" {
        fn rt_init(cfg: &RuntimeInitConfig) -> i32; // XeStatus
        fn rt_shutdown() -> i32;
        fn rt_launch_title(uri_key: &str, override_toml: &str) -> i32;
        fn rt_stop_title() -> i32;
        fn rt_update_surface(update: &SurfaceUpdate) -> i32;
        fn rt_set_thermal_mode(enabled: bool) -> i32;
        fn rt_export_diagnostic_zip(out_zip_path: &str) -> i32;
    }
}

/// Single batched per-frame FFI crossing (replaces any per-draw crossing, NG-10).
#[repr(C)]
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

#[repr(C)]
pub struct XeFramePacingTarget {
    pub target_fps: u32,         // 30, 24, or 20
    pub max_worker_threads: u32, // capped in Tier 2
    pub thermal_tier: u8,        // 0 = Cool, 1 = Warm (T1), 2 = Throttled (T2)
    pub hud_downsample: u8,      // 1 = full rate, 2/4 = shed HUD work in T1
    pub _pad: [u8; 2],
}

/// [LOCK-FREE] Pushes metrics to telemetry_ring and queries adpf_governor in one call.
#[no_mangle]
pub extern "C" fn xe_rt_on_frame_presented(
    metrics: *const XeFrameMetrics,
    out_target: *mut XeFramePacingTarget,
) -> i32;
```

---

## 2. Crate: `page_size` (16 KiB Compliance & `memfd` Helpers)
- **Bridge file:** `xenia_memory_bridge.cpp` (< 200 LOC, shared with `exception_bridge` & `writewatch_tracker`).
- **Ownership:** Caller owns returned `XeWxMapping` until `xe_mem_unmap_wx_jit` is called.

```rust
#[repr(C)]
pub struct XeWxMapping {
    pub memfd: i32,
    pub _pad: i32,
    pub rw_base: *mut u8,
    pub rx_base: *const u8,
    pub size_bytes: usize,
}

/// [LOCK-FREE] Cached sysconf(_SC_PAGESIZE) (16384 on Fold 7).
#[no_mangle]
pub extern "C" fn xe_page_size_bytes() -> usize;

/// [LOCK-FREE] Aligns value up to host_page_size(); returns 0 on overflow.
#[no_mangle]
pub extern "C" fn xe_page_align_up(value: usize) -> usize;

/// [CONTROL-PLANE] Patch P2: creates 4.5 GiB (0x120000000 + page_size) sparse guest memfd.
/// Returns fd >= 0 on success, or negative XeStatus.
#[no_mangle]
pub extern "C" fn xe_mem_create_guest_memfd(size_bytes: u64, out_fd: *mut i32) -> i32;

/// [CONTROL-PLANE] Patch P3: creates dual-mapped RW/RX JIT memfd (never RWX).
/// Returns XeStatus::JitWxMappingDenied (-7) if SELinux rejects PROT_READ|PROT_EXEC.
#[no_mangle]
pub extern "C" fn xe_mem_map_wx_jit(
    size_bytes: usize,
    preferred_rx_addr: usize, // 0xA0000000 fast path, or 0 for OS-chosen fallback
    out_mapping: *mut XeWxMapping,
    out_errno: *mut i32,
) -> i32;

/// [CONTROL-PLANE] Unmaps RW & RX aliases and closes memfd.
#[no_mangle]
pub extern "C" fn xe_mem_unmap_wx_jit(mapping: *mut XeWxMapping) -> i32;
```

---

## 3. Crate: `exception_bridge` (Async-Signal-Safe `SIGSEGV` Wrapper)
- **Design note (`UPSTREAM-AUDIT.md`):** Upstream `exception_handler_posix.cc` retains ARM64 `esr_context` decoding; `exception_bridge` installs the `sigaltstack` + `SA_SIGINFO` trampoline, routes write-watch marks to `writewatch_tracker`, and chains unhandled faults.

```rust
/// Callback invoked inside SIGSEGV/SIGBUS handler to delegate ARM64 ESR decoding to C++.
/// MUST be [ASYNC-SIGNAL-SAFE]. Returns 1 if handled, 0 to chain to previous handler.
pub type XeCppFaultHandler = extern "C" fn(
    sig: i32,
    fault_addr: *mut core::ffi::c_void,
    ucontext: *mut core::ffi::c_void,
    is_write_out: *mut u8,
) -> i32;

/// [CONTROL-PLANE] Installs 64 KiB page-aligned sigaltstack on current guest thread.
#[no_mangle]
pub extern "C" fn xe_exc_install_thread_altstack() -> i32;

/// [CONTROL-PLANE] Registers SIGSEGV/SIGBUS trampoline wrapping cpp_handler.
#[no_mangle]
pub extern "C" fn xe_exc_install_trampoline(
    guest_base: usize,
    guest_len: usize,
    cpp_handler: XeCppFaultHandler,
) -> i32;

/// [CONTROL-PLANE] Restores prior signal handlers on clean shutdown.
#[no_mangle]
pub extern "C" fn xe_exc_uninstall_trampoline() -> i32;
```

---

## 4. Crate: `writewatch_tracker` (LSE/NEON Dirty-Page Bitmap & Coalescer)
- **Granularity:** Host page size (`page_size::host_page_size()`, 16 KiB on Fold 7).
- **Miri:** Scalar bitmap & coalescer verified under `cargo miri test`.

```rust
#[repr(C)]
pub struct XeDirtyRange {
    pub guest_offset: u64,
    pub length_bytes: u64,
}

/// [CONTROL-PLANE] Allocates atomic dirty bitmap for region_bytes at runtime page size.
#[no_mangle]
pub extern "C" fn xe_ww_create(region_bytes: u64, out_handle: *mut usize) -> i32;

#[no_mangle]
pub extern "C" fn xe_ww_destroy(handle: usize) -> i32;

/// [ASYNC-SIGNAL-SAFE] [LOCK-FREE] Marks host page containing guest_offset dirty (LSE fetch_or).
#[no_mangle]
pub extern "C" fn xe_ww_mark_dirty(handle: usize, guest_offset: u64) -> i32;

/// [LOCK-FREE] Atomically swaps dirty words to 0 and coalesces adjacent dirty pages into out_ranges.
#[no_mangle]
pub extern "C" fn xe_ww_drain_ranges(
    handle: usize,
    out_ranges: *mut XeDirtyRange,
    max_ranges: usize,
    out_count: *mut usize,
) -> i32;
```
