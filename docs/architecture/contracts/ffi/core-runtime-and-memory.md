# FFI Contracts: Core Runtime & Memory Crates

Covers: **`xenia-android-runtime`** (the `xe_rt_*` facade and the host C ABI it calls), **`page_size`**, **`exception_bridge`**, **`writewatch_tracker`**.

Every function in this file is a plain `extern "C"` symbol declared in `emulator-core/src/main/cpp/include/xenia_android_ffi.h` (Rust-owned) or `xenia_host.h` (host-owned). There is no `cxx` bridge. Layers, top to bottom: Kotlin app, JNI bridges (`emulator-core/src/main/cpp/bridges/`), Rust runtime (`xe_rt_*`), host C ABI (`xe_host_*`), C++ emulator host (`emulator-core/src/main/cpp/host/`), patched Xenia core. The decision record is [ADR-0011](../../adr/0011-emulator-host-and-vulkan-loader-baseline.md); commands and measured results are in [m4-verification.md](../../m4-verification.md).

---

## 1. Crate: `xenia-android-runtime` (Facade & Lifecycle)
- **Bridge files:** `lifecycle_jni.cpp`, `surface_jni.cpp`, `xenia_telemetry_bridge.cpp` (each < 200 LOC).
- **Thread safety:** `[CONTROL-PLANE]`; `xe_rt_on_frame_presented` is called from the host UI thread and allocates nothing (it holds the ring's producer mutex briefly). The runtime never holds its own lock across a call into the host.
- **Not-linked build:** without an upstream tree the library links `host/host_stub.cc`, every `xe_host_*` call returns `XE_STATUS_CORE_NOT_LINKED` (-18), `xe_rt_init` and `xe_rt_update_surface` still return `XE_STATUS_OK`, and `xe_rt_core_status()` is `0`.

```c
// Unified status codes (XeStatus). 1 is not an error. The values are part of the C ABI.
XE_STATUS_RESTART_REQUIRED = 1   // the title stopped; the process must restart before the next launch
XE_STATUS_OK = 0
XE_STATUS_INVALID_ARG = -1          XE_STATUS_NOT_INITIALIZED = -2
XE_STATUS_ALREADY_INITIALIZED = -3  XE_STATUS_OUT_OF_MEMORY = -4
XE_STATUS_IO_ERROR = -5             XE_STATUS_PERMISSION_DENIED = -6
XE_STATUS_JIT_WX_MAPPING_DENIED = -7
XE_STATUS_DRIVER_SHA_MISMATCH = -8  XE_STATUS_DRIVER_ZIP_UNSAFE = -9
XE_STATUS_DRIVER_ELF_INVALID = -10  XE_STATUS_DRIVER_LOAD_FAILED = -11
XE_STATUS_CACHE_CORRUPT = -12       XE_STATUS_CACHE_STORAGE_LOW = -13
XE_STATUS_RING_FULL = -14           XE_STATUS_RING_EMPTY = -15
XE_STATUS_AUDIO_STREAM_DISCONNECTED = -16
XE_STATUS_UNSUPPORTED_PLATFORM_API = -17
XE_STATUS_CORE_NOT_LINKED = -18     // the Xenia core is not part of this build
XE_STATUS_INTERNAL_ERROR = -99
```

```c
int32_t xe_rt_init(const uint8_t* app_dir, size_t app_dir_len,
                   const uint8_t* cache_dir, size_t cache_dir_len,
                   const uint8_t* driver_id, size_t driver_id_len,
                   uint8_t tu_debug_sysmem);
int32_t xe_rt_shutdown(void);
int32_t xe_rt_launch_title(const uint8_t* uri, size_t uri_len,
                           const uint8_t* override_toml, size_t override_len);
int32_t xe_rt_stop_title(void);
int32_t xe_rt_set_paused(uint8_t paused);
int32_t xe_rt_core_status(void);
size_t  xe_rt_last_error(char* out_ascii, size_t cap);
int32_t xe_rt_update_surface(const XeSurfaceUpdate* update);
int32_t xe_rt_set_thermal_mode(uint8_t enabled);
int32_t xe_rt_export_diagnostic_zip(const uint8_t* path, size_t path_len);
int32_t xe_rt_on_frame_presented(const XeFrameMetrics* metrics, XeFramePacingTarget* out_target);
int32_t xe_rt_flush_pgo_profile(const uint8_t* profraw_path_utf8, size_t path_len);
int32_t xe_rt_ui_touch(uint32_t pointer_id, uint8_t action, float x, float y);
int32_t xe_rt_ui_key(uint16_t virtual_key, uint8_t down);
int32_t xe_rt_ui_char(uint16_t utf16);
int32_t xe_rt_ui_wants_text(uint8_t* out_wants);
```

Behaviour the app relies on:

| Function | Contract |
|---|---|
| `xe_rt_init` | Creates `<app_dir>/xenia` and `<cache_dir>/xenia`. When `tu_debug_sysmem != 0`, it merges `sysmem` and `nobin` into `TU_DEBUG` (keeping any flags already set) in the process environment, once and before the host creates any thread, so a changed toggle reaches the driver at the next process start. Only Mesa Turnip reads the variable; its effect on Adreno 830 is unverified on device. No other driver variable is exported (`FD_DEV_FEATURES` is not set; [`../../perf-60fps.md`](../../perf-60fps.md) row F-2). It then records session metadata for the telemetry export, configures the governor with a base target of 60 fps, then calls `xe_host_start(<app_dir>/xenia, <cache_dir>/xenia)`. `XE_STATUS_ALREADY_INITIALIZED` on a second call, `XE_STATUS_INVALID_ARG` for a non-UTF-8 argument, `XE_STATUS_IO_ERROR` when a directory cannot be created. A host that is not linked is not an error. |
| `xe_rt_launch_title` | `uri` is a title key. A key starting with `/` is a host path and is passed through. Any other key must have been registered with `xe_saf_register_fd`; the runtime duplicates that descriptor, passes `/proc/self/fd/<fd>` to the host and keeps the duplicate open until the next launch or shutdown replaces it. A key that is neither returns `XE_STATUS_INVALID_ARG` with a readable last error. `override_toml` is the merged base profile; an empty string keeps the file the host already has. Returns the host's result: `XE_STATUS_OK` once the emulator thread has been started (the launch itself finishes asynchronously and is observed through the status word), `XE_STATUS_ALREADY_INITIALIZED` while a title holds the host, `XE_STATUS_INVALID_ARG` with a readable error when the TOML does not parse, `XE_STATUS_NOT_INITIALIZED` before `xe_rt_init`, `XE_STATUS_CORE_NOT_LINKED` without the core. |
| `xe_rt_core_status` | `(core linked ? 0x100 : 0) \| XeHostState`. Never negative. `0` when the core is not linked. The app polls it every 250 ms while the activity is at least `STARTED`. |
| `xe_rt_set_paused` | Forwards to `xe_host_set_paused` (section 2): the result says whether the request was accepted, and the state change shows in the status word. |
| `xe_rt_stop_title` | Calls `xe_host_stop`. Returns `XE_STATUS_OK` or `XE_STATUS_RESTART_REQUIRED` (the guest was started, so the process must restart before the next launch; the app then restarts its own process). A not-linked build returns `XE_STATUS_OK`. |
| `xe_rt_last_error` | Copies the runtime's last error, or the host's when the runtime has none, as NUL-terminated printable ASCII (other bytes become `?`) and returns the full length. A launch failure reads like `Launching the title failed: the file is not a disc image, package or executable the emulator can launch (status C00000BB)`. |
| `xe_rt_update_surface` | Records the surface and posture, then calls `xe_host_set_surface`, which blocks until the host UI thread applied it. A null `native_window_ptr` detaches. |
| `xe_rt_set_thermal_mode` | Sets the governor's Thermal Mode flag; takes effect on the next frame report. |
| `xe_rt_on_frame_presented` | Called by the host about twice a second with window averages (not per frame). Pushes one 64-byte `TelemetrySlot` into the ring and returns the governor's pacing target. See section 2.2. |
| `xe_rt_export_diagnostic_zip` | Drains the ring into an uncompressed ZIP with `telemetry.json` and `runtime_info.txt`. |
| `xe_rt_ui_touch` / `xe_rt_ui_key` / `xe_rt_ui_char` | `[CONTROL-PLANE]`. Forwards game-surface touch, a Xenia virtual key, or one UTF-16 code unit to the host window so guest dialogs (including create-profile) can be tapped and typed. `action` is 0 down, 1 up, 2 cancel, 3 move. `XE_STATUS_NOT_INITIALIZED` before `xe_rt_init`, `XE_STATUS_INVALID_ARG` for a bad action, key 0 or character 0. The JNI bridge is `ui_input_jni.cpp`. |
| `xe_rt_ui_wants_text` | Writes 1 when a guest dialog has an ImGui text field focused, else 0. The app shows the onboard keyboard while this is 1. |
| `xe_rt_flush_pgo_profile` | `[CONTROL-PLANE]`. Called from the app's lifecycle hook (JNI `nativeRtFlushPgoProfile` in `lifecycle_jni.cpp`), because Android can kill the process without running `atexit` handlers. `profraw_path_utf8` is the absolute path of the `.profraw` file to write, in a directory the app can write to. LLVM's `%p`/`%m` patterns are allowed. It needs no `xe_rt_init` first. It returns `XE_STATUS_INVALID_ARG` for an empty path, a path containing NUL, a non-UTF-8 path, or `path_len >= 4096` (`PATH_MAX`, which counts the terminating NUL; `xenia-android-runtime/src/lib.rs:211-223`). In a library built with the `pgo_instrument` feature (an instrumented `-Cprofile-generate` build), it calls `__llvm_profile_set_filename(path)` then `__llvm_profile_write_file()`, and returns `XE_STATUS_IO_ERROR` when the write reports failure. In any other build it writes nothing and returns `XE_STATUS_OK`, so the app can call it unconditionally. Calls must not overlap. The app calls it from one lifecycle thread. Any speedup from the resulting profile is unverified on device. |

**Removed exports (2026-12-24, [`../../perf-60fps.md`](../../perf-60fps.md) section 4).** `xe_rt_get_swapchain_pacing` with `XeSwapchainPacingConfig` is removed. No C++ code read it, upstream already requests `max(3, minImageCount)` swapchain images, capped at `maxImageCount` when the surface reports one (`vulkan_presenter.cc:1227-1233`), and patch P19 makes FIFO the Android default. `xe_rust_free_bytes` is removed because no function hands a Rust-allocated buffer to C. Every export copies into memory the caller owns.

```c
typedef struct XeFrameMetrics {
    uint64_t frame_index, frame_time_ns, cpu_work_ns, gpu_work_ns;
    uint32_t draw_calls, gmem_loads, gmem_stores, fbo_switches, shader_compile_stalls;
    uint32_t pipeline_cache_hits, pipeline_cache_lookups;
    uint64_t jit_cache_used_bytes, jit_cache_cap_bytes;
} XeFrameMetrics;

typedef struct XeFramePacingTarget {
    uint32_t target_fps;         // 60 base; 24 in tier 1; 20 in tier 2 (min(base, ...))
    uint32_t max_worker_threads; // 6, 4 or 2 by tier
    uint8_t  thermal_tier;       // 0 = Cool, 1 = Warm (T1), 2 = Throttled (T2)
    uint8_t  hud_downsample;     // 1 = full rate, 2 / 4 = shed HUD work in T1 / T2
    uint8_t  _pad[2];
} XeFramePacingTarget;
```

---

## 2. Emulator host C ABI (`xe_host_*`, `xenia_host.h`)

The Rust runtime owns policy and calls down into this interface. `host/host.cc`, `host_ui.cc`, `host_audio.cc` and `host_input.cc` implement it when the patched core is linked (`-PxeniaUpstreamDir`); `host/host_stub.cc` implements it otherwise. Every function is callable from any thread and returns an `XeStatus` unless stated.

```c
typedef enum XeHostState {   // part of the C ABI; never renumbered
    XE_HOST_STATE_IDLE = 0,      // no title
    XE_HOST_STATE_BOOTING = 1,   // the emulator thread is setting up or launching
    XE_HOST_STATE_RUNNING = 2,
    XE_HOST_STATE_PAUSED = 3,
    XE_HOST_STATE_STOPPING = 4,
    XE_HOST_STATE_FAILED = 5,    // the last launch failed; see xe_host_last_error
} XeHostState;

typedef struct XeHostStats {
    uint64_t frame_count;  // guest swaps since launch
    uint32_t fps_milli;    // 1000 * guest frames per second, 500 ms window
    uint32_t title_id;     // 0 until the title module is loaded
    uint8_t  state;        // XeHostState
    uint8_t  _pad[7];
} XeHostStats;             // 24 bytes, 8-byte aligned

int32_t xe_host_is_linked(void);                       // 1 with the core, else 0
int32_t xe_host_start(const char* storage_root, const char* cache_root);
int32_t xe_host_set_surface(void* native_window, uint32_t width_px, uint32_t height_px);
int32_t xe_host_launch(const char* host_path, const char* config_toml);
int32_t xe_host_set_paused(uint8_t paused);
int32_t xe_host_stop(void);
int32_t xe_host_get_stats(XeHostStats* out_stats);
size_t  xe_host_last_error(char* out_utf8, size_t cap);
int32_t xe_host_ui_touch(uint32_t pointer_id, uint8_t action, float x, float y);
int32_t xe_host_ui_key(uint16_t virtual_key, uint8_t down);
int32_t xe_host_ui_char(uint16_t utf16);
int32_t xe_host_ui_wants_text(uint8_t* out_wants);
```

| Function | Contract |
|---|---|
| `xe_host_start` | One-time process setup: creates `<storage_root>`, `<storage_root>/content` and `<cache_root>`, initialises the Android base layer and starts the host UI thread. Idempotent. Paths are NUL-terminated UTF-8 app-private directories. |
| `xe_host_set_surface` | Attaches the `ANativeWindow` the presenter draws to, or detaches with NULL. Blocks until the host UI thread applied the change, so the caller may release its own reference on return; the host holds its own. `XE_STATUS_NOT_INITIALIZED` before `xe_host_start`. |
| `xe_host_launch` | Starts a title on the emulator thread and returns at once. `host_path` is a host file path (`/proc/self/fd/N` for a Storage Access Framework document). `config_toml` is validated first (`XE_STATUS_INVALID_ARG` plus a readable error), then written to `<storage_root>/xenia-edge.config.toml` before the emulator is created; NULL or empty keeps the existing file. `XE_STATUS_ALREADY_INITIALIZED` while the state is anything but IDLE or FAILED. A failure after this call returns is reported through the state (FAILED) and `xe_host_last_error`. A launch that fails before the guest starts leaves the process usable for the next launch. |
| `xe_host_set_paused` | Records the wanted pause state and returns at once; it never waits for the guest. `XE_STATUS_OK` when the request is accepted (state RUNNING or PAUSED, also while an earlier request is still being applied), `XE_STATUS_NOT_INITIALIZED` otherwise, including while the title is BOOTING. A host worker mutes audio output, suspends every guest thread at a safepoint through the core's cooperative guest scheduler and only then reports PAUSED; resuming releases exactly the threads it suspended. Guest time is the raw host clock (`clock_no_scaling = true`), so a resumed title sees the elapsed time. A guest thread that never reaches a safepoint keeps the state at RUNNING. |
| `xe_host_stop` | `XE_STATUS_OK` when nothing had reached the guest (a launch in progress backs out on its own); `XE_STATUS_RESTART_REQUIRED` (1) once a guest has started: one title runs per process, so the process must restart before the next launch. |
| `xe_host_get_stats` | Frame counter, window-average frame rate, title ID and state. |
| `xe_host_last_error` | Copies the last launch or setup error as NUL-terminated UTF-8 and returns the full length in bytes (0 when none). While STOPPING after a title ended by itself, the text is the reason (`The title exited`, `The title ended`, `The next title could not be launched`). |
| `xe_host_ui_touch` / `xe_host_ui_key` / `xe_host_ui_char` | Queues the event onto the host UI thread. ImGui receives it only while a dialog is open. Coordinates are pixels in the attached surface. `XE_STATUS_NOT_INITIALIZED` before `xe_host_start`. |
| `xe_host_ui_wants_text` | Writes 1 when the last ImGui frame had a focused text field in an open dialog, else 0. |

### 2.1 State transitions

IDLE -> BOOTING on `xe_host_launch`; BOOTING -> RUNNING when the title module is loaded; BOOTING -> FAILED on a launch error; RUNNING <-> PAUSED through `xe_host_set_paused`; RUNNING or PAUSED -> STOPPING on `xe_host_stop` or when the title ends. BOOTING -> STOPPING on `xe_host_stop`; STOPPING -> IDLE when no guest had started (the process stays usable). Once a guest has started, the next launch from STOPPING needs a new process. The host acquires the thermal manager when the state first reaches RUNNING.

### 2.2 Calls the host makes back into the Rust runtime

| Symbol | Used for |
|---|---|
| `xe_audio_init`, `xe_audio_shutdown`, `xe_audio_submit_f32`, `xe_audio_set_volume`, `xe_audio_get_position`, `xe_aaudio_start`, `xe_aaudio_stop` | Audio output. The audio driver class `RustAudioDriver` (and `RustAudioSystem`, which creates it) lives in `host/host_audio.cc`; the host injects it into `Emulator::Setup`, so no upstream patch is involved. See [media-and-io.md](media-and-io.md). |
| `xe_input_connected_mask`, `xe_input_poll_state` | The host's `AndroidInputDriver` (`host_input.cc`) reports the pad state that the app pushed with `xe_input_push_*`. |
| `xe_rt_on_frame_presented` | Every 500 ms on the host UI thread, with the window-average frame time (`cpu_work_ns` carries the whole average; the CPU/GPU split is not measured). Skipped when the window had no swap. The returned target is applied to upstream's `framerate_limit` only while `thermal_tier != 0`, as `min(profile limit, target_fps)`; at tier 0 the profile's own limit (0 = unlimited) is restored. The limit throttles presentation in the GPU command processor; guest vblank timing is unchanged. |
| `xe_adpf_ndk_start(NULL, 0, 0)`, `xe_adpf_ndk_poll_headroom`, `xe_adpf_ndk_stop` | Thermal headroom polling every 500 ms while the title runs; no performance hint session is created. See [gpu-thermal-and-telemetry.md](gpu-thermal-and-telemetry.md). |
| `xe_vulkan_get_injected_handle` | Called by upstream patch P1 and, before the graphics system is created, by the host: a handle that exports `vkGetInstanceProcAddr` and `vkDestroyInstance`. A launch fails with a reason when the handle is null or lacks either symbol. See [gpu-thermal-and-telemetry.md](gpu-thermal-and-telemetry.md). |
| `xe_mem_create_guest_memfd` | Called by upstream patch P2 for the guest memory file (section 3). |

The host also votes for the display rate with `ANativeWindow_setFrameRate` (60, the console's video output rate, or the active frame limit), so the 120 Hz panel can settle on an exact multiple. It is a hint to the compositor.

---

## 3. Crate: `page_size` (Page-Size Helpers & `memfd` Helpers)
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

/// [LOCK-FREE] Cached sysconf(_SC_PAGESIZE) (4096 on the verified Fold 7; 16384 on a 16 KiB kernel).
#[no_mangle]
pub extern "C" fn xe_page_size_bytes() -> usize;

/// [LOCK-FREE] Aligns value up to host_page_size(); returns 0 on overflow.
#[no_mangle]
pub extern "C" fn xe_page_align_up(value: usize) -> usize;

/// [CONTROL-PLANE] Patch P2: creates the sparse guest memory file. Patch P2 passes the length of
/// the file mapping the core creates for its guest memory arena (a sparse file). Returns XE_STATUS_OK and writes the
/// descriptor to out_fd, or a negative XeStatus (the upstream caller then falls back to ASharedMemory).
#[no_mangle]
pub extern "C" fn xe_mem_create_guest_memfd(size_bytes: u64, out_fd: *mut i32) -> i32;

/// [CONTROL-PLANE] Creates a dual-mapped RW/RX JIT memfd (never RWX).
/// Returns XeStatus::JitWxMappingDenied (-7) if SELinux rejects PROT_READ|PROT_EXEC.
/// Exported and covered by host tests; no host code or upstream patch calls it.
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

## 4. Crate: `exception_bridge` (Async-Signal-Safe `SIGSEGV` Wrapper)
- **Design note (`UPSTREAM-AUDIT.md`):** Upstream `exception_handler_posix.cc` retains ARM64 `esr_context` decoding; `exception_bridge` installs the `sigaltstack` + `SA_SIGINFO` trampoline, routes write-watch marks to `writewatch_tracker`, and chains unhandled faults.
- **Callers:** none in the host or in an upstream patch; the functions are exported and covered by host tests.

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

`xe_exc_bind_writewatch(size_t writewatch_handle)` is also declared in `xenia_android_ffi.h`. It binds a `writewatch_tracker` handle to the trampoline, and `0` unbinds. Faults are accepted only inside `[guest_base, guest_base + guest_len)` and are marked at offset `fault_addr - guest_base`. No `physical_membase` bound applies: upstream watches its virtual views ([`../../perf-60fps.md`](../../perf-60fps.md) row M-7).

The control-plane calls behave as follows. `xe_exc_install_trampoline`, `xe_exc_bind_writewatch` and `xe_exc_uninstall_trampoline` are serialised by one control-plane mutex, so they may be called from different threads. The fault path takes no lock (`exception_bridge/src/lib.rs:39-129`).

| Call | Returns | Effect |
|---|---|---|
| `xe_exc_install_trampoline` | `XE_STATUS_INVALID_ARG` for `guest_len == 0` or a range that overflows. `XE_STATUS_ALREADY_INITIALIZED` when a trampoline is installed. If the OS `sigaction` step fails, the registration is undone and that error is returned. | Clears any earlier write-watch binding, because a binding is valid only for the range it was checked against. |
| `xe_exc_bind_writewatch(0)` | `XE_STATUS_OK`, installed or not | Unbinds. |
| `xe_exc_bind_writewatch(h)`, `h != 0` | `XE_STATUS_NOT_INITIALIZED` when no trampoline is installed. `XE_STATUS_INVALID_ARG` when `h` does not resolve to a live bitmap (unknown, destroyed, or from a reused slot) or the bitmap covers fewer bytes than `guest_len`. Otherwise `XE_STATUS_OK`. | Replaces the current binding. |
| `xe_exc_uninstall_trampoline` | `XE_STATUS_NOT_INITIALIZED` when nothing is installed | Clears the range, the handler and the binding, then restores the saved `SIGSEGV`/`SIGBUS` actions. |

An unhandled fault (outside the range, or declined by the C++ handler) is passed to the action saved at install, without uninstalling ours. A `SA_SIGINFO` handler is called directly with the kernel's three arguments, and a one-argument handler with the signal number. A saved `SIG_DFL` is reset and re-raised, so the default action (process termination) runs. A saved `SIG_IGN` is treated the same as `SIG_DFL`. `SIGSEGV` and `SIGBUS` here are synchronous faults: returning from the handler would re-execute the faulting instruction and fault again forever, and POSIX leaves ignoring them undefined. An unhandled fault therefore always terminates the process unless a real handler was saved (`exception_bridge/src/lib.rs:381-413`).

A binding does not keep the handle alive. Unbind with `xe_exc_bind_writewatch(0)` before `xe_ww_destroy`. If a destroyed handle is still bound, it no longer resolves: the C++ handler still runs for faults in range, but their writes are not recorded in any bitmap.

**Never install alongside upstream.** In the shipped host, upstream's `exception_handler_posix.cc` owns `SIGSEGV`, `SIGBUS`, `SIGILL` and `SIGTRAP` ([ADR-0011](../../adr/0011-emulator-host-and-vulkan-loader-baseline.md)). `xe_exc_install_trampoline` must not be called in a process where the Xenia core is linked. Wiring it needs an ADR.

---

## 5. Crate: `writewatch_tracker` (LSE/NEON Dirty-Page Bitmap & Coalescer)
- **Granularity:** Host page size (`page_size::host_page_size()`; 4096 bytes on the verified Fold 7).
- **Miri:** Scalar bitmap & coalescer verified under `cargo miri test`.
- **Callers:** none in the host or in an upstream patch; the functions are exported and covered by host tests.
- **Handles are opaque.** Callers store and pass the `usize` they receive and never derive one. `0` is never a valid handle. At most 64 handles are live at once; `xe_ww_create` returns `XE_STATUS_OUT_OF_MEMORY` when the table is full. Each handle carries a slot generation, and `xe_ww_destroy` advances it. After a destroy, that handle, and any copy of it, gets `XE_STATUS_INVALID_ARG` from every `xe_ww_*` call, even once the slot is reused for a new handle. A second `xe_ww_destroy` of the same handle also returns `XE_STATUS_INVALID_ARG` (`writewatch_tracker/src/lib.rs:238-264, 307-335`). The low 8 bits of a handle hold the slot, and the rest hold the generation modulo its width. On a 64-bit `usize` (arm64, the shipped target) that is 56 bits. On a 32-bit `usize` it is 24 bits, and it wraps after 2^24 destroys of one slot. After a wrap, a handle that old would match the slot's current generation again, so callers must not keep handles across that many destroys of the same slot.
- **Destroy.** `xe_ww_destroy` is `[CONTROL-PLANE]` and may block: it spins until in-flight `xe_ww_mark_dirty`/`xe_ww_drain_ranges` calls on that handle have returned. It must not be called from a signal handler. Unbind the handle from `exception_bridge` first (section 4).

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
