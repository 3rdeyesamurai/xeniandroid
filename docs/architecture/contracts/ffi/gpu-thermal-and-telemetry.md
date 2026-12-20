# FFI Contracts: GPU Driver, Pipeline Cache, Thermal & Telemetry Crates

Covers: **`turnip_loader`**, **`pipeline_cache_store`**, **`adpf_governor`**, **`telemetry_ring`**.

---

## 1. Crate: `turnip_loader` (SHA-256 Verify, Isolated Namespace & `TU_DEBUG=sysmem`)
- **Bridge file:** `xenia_vulkan_bridge.cpp` (< 200 LOC, shared with `pipeline_cache_store`).
- **Invariant:** Zero `DT_NEEDED libvulkan.so` (`GATE-C6`); never falls back silently to system Vulkan (`NG-5`).

```rust
#[cxx::bridge(namespace = "xe::android::driver")]
mod ffi {
    enum DriverVerifyStatus { Verified = 0, Unverified = 1, Mismatch = 2 }

    struct DriverInfo {
        driver_id: String,
        display_name: String,
        sha256_hex: String,
        mesa_commit: String,
        status: DriverVerifyStatus,
        is_bundled: bool,
    }

    extern "Rust" {
        /// [CONTROL-PLANE] Verifies ZIP (SHA-256, Zip-Slip, symlink, size <= 64 MiB, ELF64 AArch64),
        /// extracts to app-private dir, and registers driver.
        fn driver_import_zip(zip_fd: i32, known_manifest_json: &str, out_info: &mut DriverInfo) -> i32;
        fn driver_list() -> Vec<DriverInfo>;
        fn driver_select_active(driver_id: &str) -> i32;
        fn driver_delete(driver_id: &str) -> i32;
    }
}

/// [CONTROL-PLANE] Patch P1: sets/clears TU_DEBUG=sysmem per enable_sysmem_fallback,
/// then invokes adrenotools_open_libvulkan(ADRENOTOOLS_DRIVER_CUSTOM) in isolated namespace.
/// On failure, rolls back active driver to last known-good and returns negative XeStatus.
#[no_mangle]
pub extern "C" fn xe_turnip_open_vulkan(
    driver_id_utf8: *const u8,
    driver_id_len: usize,
    native_lib_dir_utf8: *const u8,
    native_lib_dir_len: usize,
    enable_sysmem_fallback: u8,
    out_dlopen_handle: *mut *mut core::ffi::c_void,
) -> i32;
```

---

## 2. Crate: `pipeline_cache_store` (Adaptive 4 GiB LRU Store)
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

## 3. Crate: `adpf_governor` (Closed-Loop ADPF + 1 Hz `AThermal` Ladder)
- **Bridge file:** `xenia_telemetry_bridge.cpp` (< 200 LOC, shared with `telemetry_ring`).
- **Safety:** `#[forbid(unsafe_code)]` in core state machine; zero-alloc, lock-free on frame hot path (`FR-THM-5`).
- **Default Hysteresis (`FR-THM-4`):** Enter T1 at headroom >= 0.80, exit < 0.70; enter T2 at >= 0.95, exit < 0.85; min dwell 30 s; Thermal Mode shifts thresholds earlier (-0.10) within 2 s mid-game (`US-THM-2`).

```rust
/// [CONTROL-PLANE] Starts 1 Hz AThermal poller & ADPF PerformanceHint session (degrades gracefully per EC-13).
#[no_mangle]
pub extern "C" fn xe_adpf_init(target_fps: u32, thermal_mode_enabled: u8) -> i32;

/// [LOCK-FREE] Toggles Thermal Mode mid-session without restart.
#[no_mangle]
pub extern "C" fn xe_adpf_set_thermal_mode(enabled: u8) -> i32;

/// [LOCK-FREE] Reports actual frame work duration (ns) & returns current pacing target.
#[no_mangle]
pub extern "C" fn xe_adpf_step(
    actual_work_ns: u64,
    now_monotonic_ns: u64,
    out_target: *mut XeFramePacingTarget,
) -> i32;

#[no_mangle]
pub extern "C" fn xe_adpf_shutdown() -> i32;
```

---

## 4. Crate: `telemetry_ring` (Lock-Free Ring & Export)
- Full binary layout & atomic protocol specified in [../telemetry_ring.md](../telemetry_ring.md) and JSON export schema in [../telemetry_ring.schema.json](../telemetry_ring.schema.json).

```rust
/// [LOCK-FREE] Pushes one 64-byte cache-line-aligned telemetry record (overwrites/drops if full).
#[no_mangle]
pub extern "C" fn xe_tel_push_record(record_64b: *const u8) -> i32;

/// [LOCK-FREE] Non-blocking consumer read of latest HUD summary snapshot.
#[no_mangle]
pub extern "C" fn xe_tel_snapshot_hud(out_json_buf: *mut u8, buf_cap: usize, out_len: *mut usize) -> i32;

/// [CONTROL-PLANE] Exports buffered ring records to JSON (matching telemetry_ring.schema.json) or CSV.
#[no_mangle]
pub extern "C" fn xe_tel_export(out_path_utf8: *const u8, path_len: usize, format: u8) -> i32; // 0=JSON, 1=CSV
```
