# FFI Conventions & Bridge Budget (All 14 Rust Crates)

## 1. Unified Panic-Free Status Codes (`XeStatus`)

Every `extern "C"` function returns `i32` (`XeStatus`) unless its spec says otherwise. Zero Rust panics or C++ exceptions may cross the FFI boundary (`RK-12`). The values below are part of the C ABI (`xenia_android_ffi.h`) and are never renumbered.

```rust
#[repr(i32)]
pub enum XeStatus {
    RestartRequired = 1,           // not an error: the title stopped, the process must restart before the next launch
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
    DriverLoadFailed = -11,        // FR-DRV-6: the driver library cannot be loaded or exports no vkGetInstanceProcAddr; xe_rt_last_error names the reason
    CacheCorrupt = -12,            // FR-PLC-5: xxh3 checksum mismatch
    CacheStorageLow = -13,         // FR-PLC-4: volume free space < 2 GiB floor
    RingFull = -14,                // Non-blocking ring full (drop / backpressure)
    RingEmpty = -15,               // Non-blocking ring empty
    AudioStreamDisconnected = -16, // FR-AUD-4: route change rebuild pending
    UnsupportedPlatformApi = -17,  // EC-13: e.g., AThermal unavailable -> degraded mode
    CoreNotLinked = -18,           // the library was built without the Xenia core (host_stub.cc)
    InternalError = -99,
}
```

## 2. Thread-Safety & Async-Signal-Safety Annotations
- **`[RT-SAFE]`:** Zero heap allocation, zero locks, zero syscalls, bounded O(1) time (safe inside AAudio callback).
- **`[ASYNC-SIGNAL-SAFE]`:** Safe inside `SIGSEGV`/`SIGBUS` signal handler on `sigaltstack`.
- **`[LOCK-FREE]`:** Uses atomics only (`Acquire`/`Release`/`Relaxed`); never blocks.
- **`[CONTROL-PLANE]`:** Called from UI/lifecycle threads; may acquire rank-1/rank-2 locks or do bounded I/O.

## 3. Complete 14-Crate FFI & C++ Bridge Budget Table (`GATE-C7`)

Every file under `emulator-core/src/main/cpp/bridges/` (ten bridge sources and `jni_utf8.h`) is strictly **< 200 LOC**. The bridges are JNI or thin C wrappers over the `extern "C"` symbols in `xenia_android_ffi.h`; there is no `cxx` bridge. The emulator host (`emulator-core/src/main/cpp/host/`) is a separate layer behind the C ABI in `xenia_host.h`, specified in [core-runtime-and-memory.md](core-runtime-and-memory.md) section 2.

| # | Rust Crate | FFI Style | C++ Bridge File (< 200 LOC) | Spec File |
|---|---|---|---|---|
| 1 | `xenia-android-runtime` | `#[no_mangle] extern "C"` + `#[repr(C)]` | `lifecycle_jni.cpp`, `surface_jni.cpp`, `xenia_telemetry_bridge.cpp` | [core-runtime-and-memory.md](core-runtime-and-memory.md) |
| 2 | `page_size` | `#[repr(C)]` | `xenia_memory_bridge.cpp` (shared) | [core-runtime-and-memory.md](core-runtime-and-memory.md) |
| 3 | `exception_bridge` | `#[repr(C)]` | `xenia_memory_bridge.cpp` (shared) | [core-runtime-and-memory.md](core-runtime-and-memory.md) |
| 4 | `writewatch_tracker` | `#[repr(C)]` | `xenia_memory_bridge.cpp` (shared) | [core-runtime-and-memory.md](core-runtime-and-memory.md) |
| 5 | `audio_pipeline` | `#[repr(C)]` | `aaudio_bridge.cpp` (NDK AAudio stream); the audio driver class is in `host/host_audio.cc` (no upstream patch) | [media-and-io.md](media-and-io.md) |
| 6 | `saf_vfs` | `#[repr(C)]` | `saf_fd_jni.cpp` | [media-and-io.md](media-and-io.md) |
| 7 | `xex_iso_reader` | `#[repr(C)]` | none (no JNI entry point) | [media-and-io.md](media-and-io.md) |
| 8 | `input_mapper` | `#[repr(C)]` | `input_ndk_bridge.cpp` | [media-and-io.md](media-and-io.md) |
| 9 | `turnip_loader` | `#[repr(C)]` | `driver_jni.cpp`, `vulkan_loader_bridge.cpp` | [gpu-thermal-and-telemetry.md](gpu-thermal-and-telemetry.md) |
| 10 | `pipeline_cache_store` | `#[repr(C)]` | none (not declared in `xenia_android_ffi.h`, not connected to the core) | [gpu-thermal-and-telemetry.md](gpu-thermal-and-telemetry.md) |
| 11 | `adpf_governor` | `#[repr(C)]` | `adpf_ndk_bridge.cpp` (NDK thermal and performance-hint calls), `xenia_telemetry_bridge.cpp` (shared) | [gpu-thermal-and-telemetry.md](gpu-thermal-and-telemetry.md) |
| 12 | `telemetry_ring` | `#[repr(C)]` | `xenia_telemetry_bridge.cpp` (shared) | [gpu-thermal-and-telemetry.md](gpu-thermal-and-telemetry.md) |
| 13 | `gpu_mem_pool` | none (library-only; no `#[no_mangle]` symbol, not linked into the runtime) | none | [../../perf-60fps.md](../../perf-60fps.md) section 3.6; [ADR-0005](../../adr/0005-twelve-crate-rust-workspace.md) amendment 1 |
| 14 | `xenos_texture` | none (library-only; no `#[no_mangle]` symbol, not linked into the runtime) | none | [../../perf-60fps.md](../../perf-60fps.md) section 3.7; [ADR-0005](../../adr/0005-twelve-crate-rust-workspace.md) amendment 1 |

Rust-owned memory never crosses the FFI. Every export writes into a buffer the caller owns, so there is no Rust deallocator export (`xe_rust_free_bytes` was removed on 2026-12-24).
