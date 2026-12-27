# FFI Contracts: GPU Driver, Pipeline Cache, Thermal & Telemetry Crates

Covers: **`turnip_loader`**, **`pipeline_cache_store`**, **`adpf_governor`**, **`telemetry_ring`**.

All functions are plain `extern "C"` symbols declared in `emulator-core/src/main/cpp/include/xenia_android_ffi.h` (except where a section says otherwise). The decision record for the Vulkan loader is [ADR-0011](../../adr/0011-emulator-host-and-vulkan-loader-baseline.md); derived constants are in [wolfram-derivations.md](../../wolfram-derivations.md).

---

## 1. Crate: `turnip_loader` (SHA-256 Verify, Isolated Namespace & Vulkan Loader Selection)
- **Bridge files:** `driver_jni.cpp`, `vulkan_loader_bridge.cpp` (each < 200 LOC).
- **Invariant:** Zero `DT_NEEDED libvulkan.so` (`GATE-C6`). The Android system loader is opened at run time with `dlopen("libvulkan.so")` and is the loader the emulator core uses unless a driver package both loads and exports `vkGetInstanceProcAddr`.
- **Driver packages:** a bundled or imported Turnip package is a Mesa HAL module that exports only `HMI`. Using it needs a hooked loader (libadrenotools), which this repository does not vendor, so `xe_turnip_open_vulkan` refuses it with a reason and the stock driver stays in use. The refusal text is `driver library <name> exports no vkGetInstanceProcAddr (a Mesa HAL module exports only HMI), so it cannot be used as a Vulkan loader`. Any other load failure records its own cause, including the linker's message (`driver library <name> could not be loaded: <linker message>`; other causes are `could not be read` and `is not an arm64 shared library`).

```c
int32_t xe_driver_list(uint8_t* out_json_buf, size_t buf_cap, size_t* out_len);
int32_t xe_driver_import_zip_fd(int32_t zip_fd, const uint8_t* expected_sha256_utf8, size_t expected_sha256_len,
                                const uint8_t* extract_root_utf8, size_t extract_root_len,
                                uint8_t* out_json_buf, size_t buf_cap, size_t* out_len);
int32_t xe_driver_select(const uint8_t* driver_id_utf8, size_t driver_id_len);
int32_t xe_driver_delete(const uint8_t* driver_id_utf8, size_t driver_id_len);
int32_t xe_turnip_open_vulkan(const uint8_t* driver_id_utf8, size_t driver_id_len,
                              const uint8_t* native_lib_dir_utf8, size_t native_lib_dir_len,
                              uint8_t enable_sysmem_fallback, void** out_dlopen_handle);
void*   xe_vulkan_get_injected_handle(void);
void*   xe_vulkan_get_instance_proc_addr(void);
```

| Function | Contract |
|---|---|
| `xe_driver_list` | `[CONTROL-PLANE]` JSON array of `{driver_id, display_name, sha256, mesa_commit, library, status, bundled, active}`; `status` is `verified`, `unverified` or `mismatch`. `XE_STATUS_OUT_OF_MEMORY` with the required size in `out_len` when `buf_cap` is too small. |
| `xe_driver_import_zip_fd` | `[CONTROL-PLANE]` Takes ownership of `zip_fd` on entry (closed on every path). Verifies the ZIP (SHA-256 when given, Zip Slip, symlinks, at most 32 entries and 64 MiB uncompressed, CRC-32, ELF64 AArch64 entry library `vulkan.ad08xx.so` or `libvulkan_freedreno.so`), extracts it under `extract_root` and registers the driver. Failures: `XE_STATUS_DRIVER_SHA_MISMATCH` (-8), `XE_STATUS_DRIVER_ZIP_UNSAFE` (-9), `XE_STATUS_DRIVER_ELF_INVALID` (-10). |
| `xe_driver_select`, `xe_driver_delete` | `[CONTROL-PLANE]` Select the active driver id; delete an installed driver. |
| `xe_turnip_open_vulkan` | `[CONTROL-PLANE]` Records `enable_sysmem_fallback` in the driver manager, then loads the driver's entry library: copies it into a sealed `memfd`, creates an isolated linker namespace whose parent is the `sphal` namespace (search path `/vendor/lib64:/system/lib64:<driver dir>:<native_lib_dir>`), calls `android_dlopen_ext`, retries with the `memfd` alone when the namespace load fails, and requires `dlsym("vkGetInstanceProcAddr")` to resolve (otherwise the handle is closed). `XE_STATUS_DRIVER_LOAD_FAILED` (-11) when the library cannot be loaded or exports no `vkGetInstanceProcAddr`; the active driver rolls back to the last known-good one. Every failure leaves its reason as the runtime's last error (`xe_rt_last_error`), never an empty string and never the host's last failure. |
| `xe_vulkan_get_injected_handle` | The `dlopen` handle that exports `vkGetInstanceProcAddr`: the opened custom driver when `xe_turnip_open_vulkan` succeeded, otherwise the Android system loader (opened once, cached; a failure records its reason and returns NULL). Called by upstream patch P1 and by the host before it creates the graphics system. |
| `xe_vulkan_get_instance_proc_addr` | `vkGetInstanceProcAddr` of that handle, NULL when none can be opened. |

`TU_DEBUG=sysmem` is exported into the process environment once, by `xe_rt_init`, when the stored sysmem toggle is on. The toggle changed on the Driver Manager screen therefore applies at the next app start.

---

## 2. Crate: `pipeline_cache_store` (Adaptive 4 GiB LRU Store)
- **Status:** the crate implements the store and its tests, but its `xe_pcs_*` symbols are not declared in `xenia_android_ffi.h`, no bridge exposes them and the core is not connected to them. Upstream keeps its own shader storage under `<cache_dir>/xenia`. The telemetry field `pipeline_cache_hit_permille` is therefore always 0.
- **Adaptive Cap (Gate 1 Decision #3):** `min(user_max_bytes, 4 GiB, max(0, free_bytes - 2 GiB))`.
- **Render-Thread Guarantee:** Lookup/enqueue never blocks on disk (`FR-PLC-2`); background thread compresses (`zstd`) and flushes via `.tmp` + `fsync` + atomic `rename` (`FR-PLC-5`).

```rust
#[repr(C)]
pub struct XeCacheIdentity {
    pub driver_sha256: [u8; 32],
    pub pipeline_cache_uuid: [u8; 16],
    pub vendor_id: u32,
    pub device_id: u32,
    pub title_id: u32,
    pub _pad: u32,
}

#[repr(C)]
pub struct XeCacheStats {
    pub current_bytes: u64,
    pub effective_cap_bytes: u64,
    pub hit_count: u64,
    pub miss_count: u64,
    pub eviction_count: u64,
    pub memory_only_mode: u8, // 1 if free_bytes < 2 GiB
    pub _pad: [u8; 7],
}

#[no_mangle]
pub extern "C" fn xe_pcs_open(
    cache_dir_utf8: *const u8,
    cache_dir_len: usize,
    user_max_bytes: u64,
    identity: *const XeCacheIdentity,
    out_handle: *mut usize,
) -> i32;

/// [LOCK-FREE / SHORT-RWLOCK] Reads decompressed blob into caller buffer; returns bytes or miss.
#[no_mangle]
pub extern "C" fn xe_pcs_get(
    handle: usize,
    key_xxh3: u64,
    out_buf: *mut u8,
    buf_cap: usize,
    out_len: *mut usize,
) -> i32;

/// [LOCK-FREE] Non-blocking enqueue to background zstd + atomic-rename flush thread.
#[no_mangle]
pub extern "C" fn xe_pcs_put_async(
    handle: usize,
    key_xxh3: u64,
    data: *const u8,
    len: usize,
) -> i32;

#[no_mangle]
pub extern "C" fn xe_pcs_get_stats(handle: usize, out_stats: *mut XeCacheStats) -> i32;
#[no_mangle]
pub extern "C" fn xe_pcs_clear(handle: usize, title_id_or_zero_for_all: u32) -> i32;
#[no_mangle]
pub extern "C" fn xe_pcs_close(handle: usize) -> i32;
```

---

## 3. Crate: `adpf_governor` (Closed-Loop Thermal Ladder)
- **Bridge files:** `adpf_ndk_bridge.cpp` (NDK thermal and performance-hint calls, resolved with `dlsym`) and `xenia_telemetry_bridge.cpp` (shared with `telemetry_ring`), each < 200 LOC.
- **Safety:** `#![forbid(unsafe_code)]`; zero-alloc, lock-free on the frame path (`FR-THM-5`).
- **Base target and ladder:** the runtime configures a base target of 60 fps (`BASE_TARGET_FPS`). `FPS_LADDER` = 60 / 40 / 30 / 24 / 20 (the divisors of the panel's 120 Hz); a base outside the ladder falls back to 30.
- **Tier targets:** Cool (tier 0) `target_fps = base`, 6 worker threads, `hud_downsample` 1; Warm (tier 1) `min(base, 24)`, 4 threads, 2; Throttled (tier 2) `min(base, 20)`, 2 threads, 4.
- **Default hysteresis (`FR-THM-4`):** enter tier 1 at headroom >= 0.80, leave it below 0.70; enter tier 2 at >= 0.95, leave it below 0.85; every tier change after the first waits a 30 s dwell since the previous change; Thermal Mode shifts all four thresholds 0.10 earlier (`US-THM-2`). The absolute thresholds are placeholders until calibrated on a device (unverified on device).
- **Headroom source:** the host acquires the thermal manager when a title reaches RUNNING (`xe_adpf_ndk_start(NULL, 0, 0)`: headroom polling only, no performance-hint session, because that needs thread ids and a target duration) and polls `AThermal_getThermalHeadroom(manager, 5)` every 500 ms with `xe_adpf_ndk_poll_headroom`, which reports the value to the governor. When the NDK symbols are missing the governor is set degraded and the poll returns `XE_STATUS_UNSUPPORTED_PLATFORM_API` (`EC-13`). `xe_adpf_ndk_stop` releases the manager when the title ends or stops.
- **Frame input:** the host reports window averages about twice a second through `xe_rt_on_frame_presented`, so the dwell is measured on the monotonic wall clock, not on summed frame times.
- **No performance-hint session, no SoC policy, no swapchain pacing (2026-12-24).** The crate has no per-SoC ADPF or KGSL policy and no swapchain-pacing type. Both were removed because nothing used them ([`../../perf-60fps.md`](../../perf-60fps.md) rows P-4, P-7, G-9). A change that makes `xe_adpf_ndk_start` create a hint session (thread ids and a target duration) must, in the same change, add a per-SoC gate that `xe_adpf_ndk_start` consults, and name the device measurement that justifies enabling it on each SoC. Present mode and image count are upstream's (`vulkan_presenter.cc`, patch P19).

```c
int32_t xe_adpf_init(uint32_t target_fps, uint8_t thermal_mode_enabled);   // reconfigures the governor and resets tier and dwell
int32_t xe_adpf_set_thermal_mode(uint8_t enabled);
int32_t xe_adpf_report_thermal_headroom(float headroom);                   // clamped to [0.0, 2.0]
int32_t xe_adpf_set_degraded(uint8_t degraded);
int32_t xe_adpf_step(uint64_t actual_work_ns, uint64_t now_monotonic_ns, XeFramePacingTarget* out_target);
int32_t xe_adpf_shutdown(void);

int32_t xe_adpf_ndk_start(const int32_t* thread_ids, size_t thread_count, int64_t target_work_ns);
int32_t xe_adpf_ndk_poll_headroom(float* out_headroom);
int32_t xe_adpf_ndk_report_work(int64_t actual_work_ns);
void    xe_adpf_ndk_stop(void);
```

`xe_rt_on_frame_presented` calls the same `step` with `cpu_work_ns + gpu_work_ns` and returns the target. The host applies `target_fps` to upstream's `framerate_limit` only while the tier is above Cool, as `min(profile limit, target)`; at Cool it restores the profile's own limit (0 = unlimited). The governor does not read the session `driver_name`, does not branch on Turnip versus the stock driver, and does not call `sched_setaffinity` ([ADR-0014](../../adr/0014-turnip-thermal-governance-and-surgical-thread-bins.md)). Thermal policy stays driver-agnostic.

**Thread bins.** `void xe_rt_apply_thread_bins(void)` (`xenia_android_ffi.h`) is called by the host on the same 500 ms tick while a title boots or runs. The signature does not change. On every fourth call the runtime reads the names and CPU time of the process's threads from `/proc/self/task` and applies `sched_setaffinity`. Masks come from each online core's `cpu_capacity`: `all` is every such core, `slow` is every core below the largest capacity, `fast` is every core at the largest capacity. Production code must not hardcode core indices, the recorded Fold 7 masks, or a clock in GHz. When every core has the same capacity, or `fast` or `slow` is empty, the call does nothing. The runtime reads the governor tier from `GLOBAL_ADPF` (`current_tier`, and degraded); the host does not pass a new argument. Bins do not branch on `driver_name`.

While the governor is Cool and not degraded: the service bin (threads named `GPU Commands`, `GPU Frame limit`, `Audio Worker`, `Audio Media Pla`, `Guest Scheduler`, `Guest I/O`, `Kernel Dispatch`) is restricted to `slow`; compiler threads named `Vulkan Pipeline`, `Shader Translat` or `Precompile` default to `slow`; the single busiest thread whose name starts with `Guest CPU` is preferred on `fast`; every other `Guest CPU*` thread is restricted to `slow`. `GPU Commands` stays on `slow` (W11). A service or compiler thread at or above 720 per mille of one core over a scan is released to `all` and bound again at or below 460. Compiler threads are also released to `all` while the last frame report's shader-compile stall delta is non-zero, and rebound when a later report has delta 0; compiler thread count is not reduced. The preferred guest does not use 720 as a Cool overflow line.

The preferred guest, the other `Guest CPU*` threads, and the compilers are released to `all` when the tier is Warm or Throttled, when the governor is degraded, when `sched_setaffinity` fails for that thread, or when `fast` intersected with the online set is empty. Service threads keep the `slow` bin and the 720/460 rule in those tiers.

A thread that is not in a bin and that carries a bin mask inherited from the thread that started it gets `all` back. The log writer and every other unmatched thread are not placed by class. The debug property `debug.xf7.thread_bins=0` releases every bound thread within one scan. Observe placement with `Cpus_allowed_list`. The constants are W10 to W20 in `docs/architecture/wolfram-derivations.md`; Android and Linux only. No per-frame FFI is added.

---

## 4. Crate: `telemetry_ring` (Lock-Free Ring & Export)
- Full binary layout & atomic protocol specified in [../telemetry_ring.md](../telemetry_ring.md) and JSON export schema in [../telemetry_ring.schema.json](../telemetry_ring.schema.json).
- **Producer:** `xe_rt_on_frame_presented` is the only code that pushes records. **Consumers:** the HUD reads the latest slot with a seqlock snapshot (`xe_tel_snapshot_hud`); exports drain the ring.

```c
size_t  xe_telemetry_header_size(void);   // 192
size_t  xe_telemetry_slot_size(void);     // 64

/// [LOCK-FREE vs the consumer] Pushes one 64-byte telemetry record; drops it and returns XE_STATUS_RING_FULL when the ring is full.
int32_t xe_tel_push_record(const uint8_t* record_64b);

/// [LOCK-FREE] Writes the compact latest-slot summary
/// {"frame_index":N,"fps":F,"frame_time_us":N,"thermal_tier":0..2,"adpf_target_fps":N,"dropped_records":N,
///  "thermal_headroom":F,"shader_compile_stalls_total":N,"pipeline_cache_hit_rate":F,
///  "audio_underruns_total":N,"driver_name":"..."}
/// and truncates to buf_cap. An empty ring yields zeros. "thermal_headroom" is left out until the
/// system has reported one. Stall, cache and audio fields are left out until their producer has
/// reported a sample. "driver_name" is the session's driver: "System Vulkan driver" unless a
/// custom driver's library is open.
int32_t xe_tel_snapshot_hud(uint8_t* out_json_buf, size_t buf_cap, size_t* out_len);

/// [CONTROL-PLANE] Drains the ring to JSON (format 0, telemetry_ring.schema.json) or CSV (format 1).
int32_t xe_tel_export(const uint8_t* out_path_utf8, size_t path_len, uint8_t format);
```

The app calls `xe_tel_snapshot_hud` (HUD) and `xe_rt_export_diagnostic_zip` (ZIP with `telemetry.json` and `runtime_info.txt`); nothing calls `xe_tel_push_record`; `xe_tel_export` is wrapped by the JNI function `nativeTelExport` (`TelemetryBridge.export`) but no app screen calls it.
