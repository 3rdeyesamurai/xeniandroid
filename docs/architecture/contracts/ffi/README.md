# FFI Conventions & Bridge Budget (All 12 Rust Crates)

## 1. Unified Panic-Free Status Codes (`XeStatus`)

Every `extern "C"` function returns `i32` (`XeStatus`). Zero Rust panics or C++ exceptions may cross the FFI boundary (`RK-12`).

```rust
#[repr(i32)]
pub enum XeStatus {
    Ok = 0,
    InvalidArg = -1,
    NotInitialized = -2,
    AlreadyInitialized = -3,
    OutOfMemory = -4,
    IoError = -5,
    PermissionDenied = -6,
    JitWxMappingDenied = -7,       // EC-3: SELinux EACCES/EPERM on RX memfd mmap
    DriverShaMismatch = -8,        // FR-DRV-2: SHA-256 mismatch
    DriverZipUnsafe = -9,          // FR-DRV-3: Zip Slip / symlink / size bomb
    DriverElfInvalid = -10,        // FR-DRV-3: missing entry library (vulkan.ad08xx.so / libvulkan_freedreno.so) or invalid/non-AArch64 ELF64 (CRC-32 failures report DriverZipUnsafe)
    DriverLoadFailed = -11,        // FR-DRV-6: adrenotools_open_libvulkan / vkCreateInstance failed
    CacheCorrupt = -12,            // FR-PLC-5: xxh3 checksum mismatch
    CacheStorageLow = -13,         // FR-PLC-4: volume free space < 2 GiB floor
    RingFull = -14,                // Non-blocking ring full (drop / backpressure)
    RingEmpty = -15,               // Non-blocking ring empty
    AudioStreamDisconnected = -16, // FR-AUD-4: route change rebuild pending
    UnsupportedPlatformApi = -17,  // EC-13: e.g., AThermal unavailable -> degraded mode
    InternalError = -99,
}
```

## 2. Thread-Safety & Async-Signal-Safety Annotations
- **`[RT-SAFE]`:** Zero heap allocation, zero locks, zero syscalls, bounded O(1) time (safe inside AAudio callback).
- **`[ASYNC-SIGNAL-SAFE]`:** Safe inside `SIGSEGV`/`SIGBUS` signal handler on `sigaltstack`.
- **`[LOCK-FREE]`:** Uses atomics only (`Acquire`/`Release`/`Relaxed`); never blocks.
- **`[CONTROL-PLANE]`:** Called from UI/lifecycle threads; may acquire rank-1/rank-2 locks or do bounded I/O.

## 3. Complete 12-Crate FFI & C++ Bridge Budget Table (`GATE-C7`)

Every C++ bridge file under `emulator-core/src/main/cpp/bridges/` is strictly **< 200 LOC**.

| # | Rust Crate | FFI Style | C++ Bridge File (< 200 LOC) | Spec File |
|---|---|---|---|---|
| 1 | `xenia-android-runtime` | `cxx::bridge` + `#[repr(C)]` | `lifecycle_jni.cpp`, `surface_jni.cpp` | [core-runtime-and-memory.md](core-runtime-and-memory.md) |
| 2 | `page_size` | `#[repr(C)]` | `xenia_memory_bridge.cpp` (shared) | [core-runtime-and-memory.md](core-runtime-and-memory.md) |
| 3 | `exception_bridge` | `#[repr(C)]` | `xenia_memory_bridge.cpp` (shared) | [core-runtime-and-memory.md](core-runtime-and-memory.md) |
| 4 | `writewatch_tracker` | `#[repr(C)]` | `xenia_memory_bridge.cpp` (shared) | [core-runtime-and-memory.md](core-runtime-and-memory.md) |
| 5 | `audio_pipeline` | `#[repr(C)]` | `xenia_audio_bridge.cpp` (Patch P8) | [media-and-io.md](media-and-io.md) |
| 6 | `saf_vfs` | `cxx::bridge` + `#[repr(C)]` | `saf_fd_jni.cpp` | [media-and-io.md](media-and-io.md) |
| 7 | `xex_iso_reader` | `#[repr(C)]` | `saf_fd_jni.cpp` (shared) | [media-and-io.md](media-and-io.md) |
| 8 | `input_mapper` | `#[repr(C)]` | `input_ndk_bridge.cpp` | [media-and-io.md](media-and-io.md) |
| 9 | `turnip_loader` | `cxx::bridge` + `#[repr(C)]` | `xenia_vulkan_bridge.cpp` (shared) | [gpu-thermal-and-telemetry.md](gpu-thermal-and-telemetry.md) |
| 10 | `pipeline_cache_store` | `#[repr(C)]` | `xenia_vulkan_bridge.cpp` (shared) | [gpu-thermal-and-telemetry.md](gpu-thermal-and-telemetry.md) |
| 11 | `adpf_governor` | `cxx::bridge` + `#[repr(C)]` | `xenia_telemetry_bridge.cpp` (shared) | [gpu-thermal-and-telemetry.md](gpu-thermal-and-telemetry.md) |
| 12 | `telemetry_ring` | `#[repr(C)]` | `xenia_telemetry_bridge.cpp` (shared) | [gpu-thermal-and-telemetry.md](gpu-thermal-and-telemetry.md) |
