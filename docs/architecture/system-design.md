# System Design: Xenia Fold 7 APK

| Field | Value |
|---|---|
| Document | System & Component Architecture (Phase 1 deliverable) |
| Target Hardware | Samsung Galaxy Z Fold 7 — Snapdragon 8 Elite (SM8750-AC, Oryon Gen 2, ARMv8.7-A, **no SVE/SVE2**), Adreno 830 (12 MiB GMEM, chip_id `0x44050001`), 16 KiB Linux kernel page size, `arm64-v8a` |
| Upstream Base | `has207/xenia-edge`, branch `edge`, pinned commit `8f8d7a3c70a388715e58161fdddbc98f921d0b8a` (see `adr/0001-upstream-base.md`) |
| Status | Phase 1 Draft for Gate 2 |
| Source of Truth | `PRD.md` (v0.1, Gate 1 approved), `FIRM-EXECUTION-PLAN.md`, `UPSTREAM-AUDIT.md` |

---

## 1. Six-Layer Architecture

Xenia Core (`has207/xenia-edge` static libs, excluding desktop `xenia-app`/wxWidgets) remains in C++ with a minimal patch queue (`third_party/patches/xenia/`, patches P1–P10) to keep rebasing feasible (`NFR-17`). All Android-specific runtime integration, concurrency-critical hot paths, storage/driver verification, and observability live in a 12-crate Rust Cargo workspace at `emulator-core/src/main/rust/`. Every C++ Android glue file under `emulator-core/src/main/cpp/bridges/` is strictly capped at **< 200 LOC** (`GATE-C7`).

```mermaid
flowchart TB
  subgraph L6["Layer 6 — Android Shell (:app, Kotlin / Jetpack Compose)"]
    UI_LIB["Game Library & SAF Picker"]
    UI_DRV["Driver Manager (SHA-256 + ZIP Import + TU_DEBUG=sysmem)"]
    UI_POS["Posture Manager (WindowManager: Cover / Flat / Flex)"]
    UI_THM["Thermal Mode Toggle & Bypass-Charging Guide"]
    UI_INP["Controller Mapping & On-Screen Flex Controls"]
    UI_HUD["Telemetry HUD & Diagnostic Export"]
  end

  subgraph L5["Layer 5 — JNI / NDK Bridge (C++ / Kotlin, < 200 LOC per file)"]
    JNI_LIFE["lifecycle_jni.cpp (< 200 LOC)"]
    JNI_SURF["surface_jni.cpp (< 200 LOC)"]
    JNI_SAF["saf_fd_jni.cpp (< 200 LOC)"]
    JNI_INP["input_ndk_bridge.cpp (< 200 LOC)"]
  end

  subgraph L4["Layer 4 — Rust Android Runtime Workspace (12 Crates, emulator-core/src/main/rust/)"]
    RT["xenia-android-runtime (FFI Facade & Lifecycle)"]
    ADPF["adpf_governor (ADPF + Thermal Ladder)"]
    AUD["audio_pipeline (AAudio/Oboe + SPSC Ring)"]
    SAF["saf_vfs (pread FD + memfd)"]
    XIR["xex_iso_reader (Zero-Copy Prefetch Ring)"]
    TUR["turnip_loader (SHA-256 + adrenotools ns + TU_DEBUG=sysmem)"]
    PS["page_size (sysconf + 16 KiB + 4.5 GiB & JIT memfd)"]
    EXB["exception_bridge (Async-Signal-Safe SIGSEGV Wrapper)"]
    WW["writewatch_tracker (LSE/NEON Dirty Bitmap)"]
    PCS["pipeline_cache_store (Adaptive 4 GiB LRU)"]
    IM["input_mapper (AInputEvent Merger + Curves)"]
    TEL["telemetry_ring (Lock-Free Ring Buffer)"]
  end

  subgraph L3["Layer 3 — Batched C++ / Rust FFI Boundary"]
    FFI_CXX["cxx::bridge (Control, Config, SAF VFS, Driver, Lifecycle)"]
    FFI_C["#[repr(C)] extern C (Hot Path: Frame Present, Audio CB, SIGSEGV, WriteWatch, Telemetry)"]
  end

  subgraph L2["Layer 2 — Xenia Core (C++, has207/xenia-edge @ 8f8d7a3c + Patches P1-P10)"]
    XE_CPU["CPU: PPC -> HIR (VEC128 promo, DeadCRStore) -> A64Backend (x19=BackendCtx, x20=PPCContext*, x21=membase, x22-x28 alloc)"]
    XE_GPU["GPU: Command Processor, FBO-only Vulkan 1.4 + VK_KHR_dynamic_rendering, EndSubmissionIfGpuStarved (P7)"]
    XE_KRN["Kernel/HLE: xboxkrnl, xam, Boost.Context fibers, VFS, XMA2 -> rust_audio_driver (P8)"]
  end

  subgraph L1["Layer 1 — Android OS / HAL (NDK r29, 16 KiB Kernel, No libvulkan.so DT_NEEDED)"]
    OS_SAF["Storage Access Framework (ParcelFileDescriptor)"]
    OS_AAU["AAudio / Oboe Exclusive LowLatency"]
    OS_ADPF["APerformanceHint + AThermal APIs"]
    OS_MEM["memfd_create (4.5 GiB sparse guest + dual-mapped RW/RX JIT)"]
    OS_VK["Turnip A8xx vulkan.ad08xx.so (sealed memfd + android_dlopen_ext sphal namespace -> /dev/kgsl-3d0)"]
    OS_INP["AInputEvent + Vibrator/Haptics"]
  end

  UI_LIB --> JNI_SAF
  UI_DRV --> JNI_LIFE
  UI_POS --> JNI_SURF
  UI_THM --> JNI_LIFE
  UI_INP --> JNI_INP
  UI_HUD --> JNI_LIFE

  JNI_LIFE --> RT
  JNI_SURF --> RT
  JNI_SAF --> SAF
  JNI_INP --> IM

  RT --> FFI_CXX
  RT --> FFI_C
  ADPF --> FFI_C
  AUD --> FFI_C
  SAF --> FFI_CXX
  XIR --> SAF
  TUR --> FFI_CXX
  PS --> FFI_C
  EXB --> WW
  WW --> FFI_C
  PCS --> FFI_C
  IM --> FFI_C
  TEL --> FFI_C

  FFI_CXX --> XE_KRN
  FFI_CXX --> XE_GPU
  FFI_C --> XE_CPU
  FFI_C --> XE_GPU
  FFI_C --> XE_KRN

  SAF --> OS_SAF
  AUD --> OS_AAU
  ADPF --> OS_ADPF
  PS --> OS_MEM
  TUR --> OS_VK
  IM --> OS_INP
```

---

## 2. Corrections vs. Initial Execution Plan (from `UPSTREAM-AUDIT.md`)

Codebase Navigator's audit of `has207/xenia-edge` (`8f8d7a3c`) and `xenia-canary` (`1abdb0bb`) surfaced critical upstream realities that this architecture adopts directly:

| Topic | Initial Plan / PRD Assumption | Verified Upstream Reality Adopted Here |
|---|---|---|
| **ARM64 Register Map** | `x19 = PPCContext`, `x20 = virtual_membase` | **`x19 = A64BackendContext`, `x20 = PPCContext*`, `x21 = membase`**, `x22–x28` = allocatable GPRs (7), `v4–v31` = allocatable vec (28), `x0–x17` = scratch (**`x18/w18` strictly forbidden** for Android ShadowCallStack via P5). |
| **Guest RAM `memfd` Size** | 512 MiB `memfd` physical aliases | **4.5 GiB (`0x120000000` + granularity) single sparse `memfd`** (4 GiB guest virtual + 512 MiB physical) mapped into alias views at `1<<n`. |
| **W^X JIT Default** | Assumed dual-mapped by default | Upstream defaults `writable_executable_memory = true` (RWX); **Patch P3 sets `writable_executable_memory = false` by default on Android** to force dual-mapped RW/RX views, with edge's OS-chosen VA fallback if fixed `0x80000000/0xA0000000` is unavailable. |
| **Vulkan Render Target Path** | `render_target_path_vulkan = "fbo"` | Edge removed FSI and the cvar; **FBO + `VK_KHR_dynamic_rendering` is the only Vulkan path**. |
| **Zero-Copy Shared Memory** | `AHardwareBuffer` / zero-copy enabled | Edge enables `shared_memory_zero_copy` / `enable_host_buffer` (requiring `VK_EXT_external_memory_host`) on ARM64, which Mesa Turnip does not advertise. **Disable both (`false`) for Turnip bring-up** (P9) and use `writewatch_tracker`. |
| **Mid-Frame Submission** | `vulkan_mid_frame_submission_draws = 1300` | Not a cvar upstream; edge hard-codes `kMinDraws=128`/`kDrawsPerCheck=16`/`kMaxQueuedSubmissions=1` in `EndSubmissionIfGpuStarved()`. **Patch P7 (~10 LOC)** exposes `vulkan_mid_frame_submission_draws`. |
| **Inline `CNTVCT_EL0` Clock** | Unconditional `× 125/48` | Present in edge (`clock_no_scaling && clock_source_raw`); **guarded on `CNTFRQ_EL0 == 19.2 MHz`** at emit time (50 MHz guest / `CNTFRQ_EL0`), falling back to helper call if Oryon reports another frequency. |
| **Adreno 830 GMEM Glitches** | Assumed GMEM always clean | Community Turnip A830 reports GMEM write page faults; **`turnip_loader` exposes a `TU_DEBUG=sysmem` fallback toggle** prior to driver load. |
| **`exception_bridge` Scope** | Full SIGSEGV decoder in Rust | Upstream `exception_handler_posix.cc` already decodes ARM64 `esr_context` (WnR); **Rust `exception_bridge` wraps/installs the async-signal-safe trampoline and routes dirty-page marks to `writewatch_tracker`** instead of duplicating ESR decoding. |

---

## 3. Data Flow & Runtime Lifecycle

### 3.1 Boot, Driver Load, SAF Mount, and Frame Loop

```mermaid
sequenceDiagram
  autonumber
  participant App as :app (Compose / Activity)
  participant RT as xenia-android-runtime
  participant TUR as turnip_loader
  participant SAF as saf_vfs / xex_iso_reader
  participant MEM as page_size / exception_bridge
  participant XE as Xenia Core (xenia-edge A64 + Vulkan CP)
  participant PCS as pipeline_cache_store
  participant AUD as audio_pipeline
  participant TEL as telemetry_ring / adpf_governor

  App->>RT: init_runtime(app_private_dir, active_driver_id, config_toml)
  RT->>MEM: query_page_size() -> sysconf(_SC_PAGESIZE) (16384)
  RT->>TUR: load_verified_driver(driver_id, tu_debug_sysmem_flag)
  TUR-->>TUR: Verify SHA-256 against manifest, extract/check ELF arm64, optional TU_DEBUG=sysmem
  TUR->>XE: adrenotools_open_libvulkan() -> void* handle (Patch P1)
  Note over TUR,XE: Zero DT_NEEDED libvulkan.so; VK_NO_PROTOTYPES=1
  App->>SAF: register_saf_fd(detached_fd, uri_key, size_bytes)
  App->>RT: launch_title(title_uri_key, surface_native_window)
  RT->>MEM: create_guest_memfd(4.5 GiB sparse) + create_jit_memfd(RW/RX dual-map, P2/P3)
  RT->>MEM: install_sigsegv_trampoline() (wraps exception_handler_posix.cc)
  RT->>PCS: open_store(cache_dir, driver_sha256, pipeline_cache_uuid)
  RT->>AUD: start_aaudio_exclusive(16000_div_3_us_pump)
  RT->>XE: boot_xex(xex_iso_reader_handle, vk_loader_handle, surface)

  loop Every Presented Frame (Batched FFI)
    XE->>MEM: JIT emit into RW alias -> FlushCodeRange on RW+RX (P4) -> execute RX alias
    XE-->>MEM: Guest store to write-watched page -> SIGSEGV -> exception_bridge -> writewatch_tracker
    XE->>PCS: lookup/insert SPIR-V & VkPipelineCache (render thread never blocks)
    XE->>XE: Vulkan FBO + dynamic_rendering (1x eDRAM in 12 MiB GMEM, P7 mid-frame submit, pre-rotation blit)
    XE->>TEL: on_frame_presented(FrameMetrics) [single batched #[repr(C)] call]
    TEL->>TEL: Lock-free ring push
    TEL->>ADPF: report_actual_work_duration + 1 Hz AThermal headroom poll
    ADPF-->>XE: return FramePacingTarget (target_fps, worker_cap, tier)
  end
```

### 3.2 Foldable Posture & Swapchain Lifecycle

```mermaid
stateDiagram-v2
  [*] --> Cover : Closed hinge
  Cover --> Flat : Unfold (WindowManager FoldingFeature = FLAT)
  Flat --> Flex : Half-open (HALF_OPENED + HORIZONTAL)
  Flex --> Flat : Fully open
  Flat --> Cover : Fold closed
  Flex --> Cover : Fold closed

  state "Swapchain Rebuild (Single Frame Boundary)" as SW {
    [*] --> DrainPresent
    DrainPresent --> QuerySurfaceCaps : vkGetPhysicalDeviceSurfaceCapabilitiesKHR
    QuerySurfaceCaps --> CreateSwapchain : preTransform = currentTransform
    CreateSwapchain --> UpdatePreRotMatrix : Push rotation uniform to presenter blit
    UpdatePreRotMatrix --> [*]
  }

  note right of Flex
    Upper half: letterboxed game viewport
    Lower half: on-screen controls + HUD (user-toggleable)
    Audio & emulation loop continue uninterrupted
  end note
```

---

## 4. Threading & Synchronization Model

### 4.1 Thread Classes

| Thread Class | Count | Owner | Scheduling / Priority | Allowed Synchronization | Forbidden Operations |
|---|---|---|---|---|---|
| **UI / Main Thread** | 1 | Android / Compose (`:app`) | Default UI + `Choreographer` | Atomic snapshot reads from `telemetry_ring`, non-blocking `cxx` control calls | Blocking on emulation, disk I/O, Vulkan calls, or locks held by emulation threads |
| **Guest CPU / Fiber Threads** | 1–6 (capped by ADPF Tier 2) | Xenia Core (`xenia-edge` Boost.Context fibers) | ADPF PerformanceHint session members | Guest sync primitives, lock-free `writewatch_tracker` atomics, lock-free `telemetry_ring` push | Heap alloc in signal handler, JVM/JNI calls |
| **JIT Emitter / Code Cache** | Inline on Guest CPU thread (per-block mutex) | Xenia Core + `page_size` | Same as Guest CPU | Single `code_cache_write_mutex` protecting RW alias bump allocator | Concurrent RW writes without fence + `FlushCodeRange` on RW and RX aliases |
| **GPU Command Processor / Present** | 1 | Xenia Core Vulkan CP | ADPF PerformanceHint session member | `pipeline_cache_store` lock-free read / non-blocking flush queue, `writewatch_tracker` range drain | Blocking disk I/O (`FR-PLC-2`), JVM/JNI calls, per-draw FFI crossings (`NG-10`) |
| **AAudio Real-Time Callback** | 1 | Android AAudio / Oboe | `SCHED_FIFO` / Real-Time audio | Lock-free SPSC ring consumer (`Acquire`/`Release` atomics only) | **Zero** mutexes, **zero** heap allocs, **zero** syscalls, **zero** logging (`FR-AUD-2`) |
| **XMA2 Audio Pump Thread** | 1 | `audio_pipeline` (Rust) | High priority (`nice -10`) | Lock-free SPSC ring producer, `timerfd` / `clock_nanosleep` at `16000/3 µs` (~5.333 ms) | Blocking UI or GPU locks |
| **Background Utility Threads** | 3 | Rust Runtime | Low / Background priority | (1) `adpf_governor` 1 Hz `AThermal` poller; (2) `pipeline_cache_store` async zstd + atomic-rename flusher; (3) `xex_iso_reader` `pread` read-ahead worker | Taking any hot-path lock |

### 4.2 Lock Hierarchy (Deadlock Prevention)

Strict total ordering — a thread holding a lock at rank *N* may only acquire locks at rank *> N*:

1. `runtime_lifecycle_mutex` (coarse state transitions: init / launch / pause / stop / driver switch)
2. `surface_swapchain_mutex` (swapchain recreate on posture/rotation change)
3. `code_cache_write_mutex` (JIT RW alias allocation & emit)
4. `pipeline_cache_index_rwlock` (in-memory LRU metadata map; never held across disk I/O)
5. **Lock-free leaf structures (no lock):** `writewatch_tracker` bitmap, `telemetry_ring`, `audio_pipeline` SPSC ring, `adpf_governor` atomic target state.

### 4.3 Async-Signal-Safety (`exception_bridge`)

`SIGSEGV` / `SIGBUS` handlers run on an alternate signal stack (`sigaltstack`, 64 KiB, page-aligned) installed per guest thread. Inside the `exception_bridge` trampoline:
- **Allowed:** Reading `siginfo_t->si_addr`, delegating ARM64 `esr_context` (WnR) decoding to upstream `exception_handler_posix.cc`, atomic bitwise `fetch_or` on `writewatch_tracker`'s pre-allocated bitmap, `mprotect` to restore write permission, and chaining to the previous signal handler (`SA_SIGINFO`) if the fault address is outside managed guest ranges.
- **Strictly Forbidden:** `malloc`/`free`, Rust panics, `std::sync::Mutex`, formatting/logging, JNI calls, or swallowing faults outside guest memory (`EC-2`).

---

## 5. Memory Map & 16 KiB Page-Size / Dual-Mapped W^X JIT Model

### 5.1 Design Invariants
- **Runtime Page Size:** Never hardcode `4096` or `0x1000` for host allocation, protection, guard pages, or write-watch stride (`NG-6`, `EC-2`). Always query `page_size::host_page_size()` (`sysconf(_SC_PAGESIZE)`, 16,384 bytes on Galaxy Z Fold 7).
- **Only Permitted `0x1000` Constant:** The documented Xbox 360 guest `0xE0000000` physical-remap emitter offset (`+0x1000`, guarded by `NeedsPhysicalRemap()` in `xenia-edge`), tagged with `// ALLOW_4KB_GUEST_OFFSET: ADR-0003`.
- **Strict W^X:** No mapping ever holds `PROT_READ | PROT_WRITE | PROT_EXEC` simultaneously (`EC-3`); Patch P3 forces `writable_executable_memory = false` on Android.

### 5.2 Virtual & Backing Memory Layout

```mermaid
flowchart LR
  subgraph BACKING["Backing Stores (Rust page_size -> memfd_create, Patch P2)"]
    MFD_RAM["4.5 GiB Single Sparse Guest memfd\n(0x120000000 + host_page_size bytes:\n4 GiB guest virtual + 512 MiB physical, 16 KiB aligned)"]
    MFD_JIT["JIT Code Cache memfd\n(e.g., 128 MiB, 16 KiB aligned)"]
  end

  subgraph GUEST_VA["4 GiB Guest Virtual Reservation (membase in x21; views at 1<<n, n<=38 on 39-bit VA)"]
    V_LOW["0x0000_0000 .. 0x9FFF_FFFF\nVirtual / Title Heaps (16 KiB host-page-aware commit + 4 KiB translation tables)"]
    V_P0["0xA000_0000 .. 0xBFFF_FFFF\nPhysical Alias View 0 (512 MiB -> MFD_RAM physical slice)"]
    V_P1["0xC000_0000 .. 0xDFFF_FFFF\nPhysical Alias View 1 (512 MiB -> MFD_RAM physical slice)"]
    V_E0["0xE000_0000 .. 0xFFFF_FFFF\nPhysical Alias View 2 (mapped @ 16 KiB-aligned offset 0)\nA64 Emitter adds +0x1000 conditionally via NeedsPhysicalRemap()"]
  end

  subgraph JIT_VA["Dual-Mapped W^X JIT Aliases (writable_executable_memory=false, Patch P3)"]
    JIT_RW["RW Alias: mmap(PROT_READ | PROT_WRITE, MAP_SHARED, MFD_JIT, 0)\nUsed ONLY by xbyak_aarch64 emitter"]
    JIT_RX["RX Alias: mmap(PROT_READ | PROT_EXEC, MAP_SHARED, MFD_JIT, 0)\nFixed 0xA0000000 fast path OR OS-chosen VA fallback"]
  end

  subgraph GUARDS["Guard Pages"]
    GP["PROT_NONE guard pages (>= 1x host_page_size = 16 KiB)\nbordering every arena & alternate signal stack"]
  end

  MFD_RAM --> V_LOW
  MFD_RAM --> V_P0
  MFD_RAM --> V_P1
  MFD_RAM --> V_E0
  MFD_JIT --> JIT_RW
  MFD_JIT --> JIT_RX
```

### 5.3 Handling the `0xE0000000` Alias on a 16 KiB Kernel
- Xbox 360 physical heap aliases at `0xE0000000` historically mapped offset `0x1000` (4 KiB) of physical backing, which fails with `EINVAL` on a 16 KiB Android kernel.
- **Solution (already present in `has207/xenia-edge`):** Map `0xE0000000` at a 16 KiB-aligned offset (0) of the 4.5 GiB `memfd` physical slice and apply a conditional `+0x1000` displacement inside `A64Backend` via `NeedsPhysicalRemap()` (`a64_seq_util.h:301`). Edge's 16 KiB commits (`7acf88d59`, `ca42e669c`, `bb106c546`, `a415998b6`) also provide 4 KiB user-mode translation tables for sub-page protections. See `ADR-0003`.

### 5.4 Dual-Mapped W^X JIT Code Cache Maintenance
1. Allocate `MFD_JIT` via Rust `page_size` (`memfd_create("xenia_jit_cache", MFD_CLOEXEC)`, `ftruncate` to a multiple of `host_page_size()`).
2. Create two separate `MAP_SHARED` mappings: `rw_base` (`PROT_READ | PROT_WRITE`) and `rx_base` (`PROT_READ | PROT_EXEC`). If fixed VA `0xA0000000` is unavailable on Android's 39-bit VA layout, edge automatically falls back to OS-chosen VAs with encoded rel32 indirection.
3. On JIT emit at offset `off` of length `len`:
   - Write A64 instructions to `rw_base + off` (enforcing zero SVE and zero `x18/w18`).
   - Execute `FlushCodeRange` (`__builtin___clear_cache` → `dc cvau` / `dsb ish` / `ic ivau` / `dsb ish` / `isb`) on **both** `rw_base + off` and `rx_base + off` (Patch P4).
   - Branch to `rx_base + off`.
4. If Android SELinux rejects `PROT_READ | PROT_EXEC` on the `memfd` (`EACCES`/`EPERM`), abort launch cleanly with structured error `RuntimeError::JitWxMappingDenied(errno)` (`EC-3`).

### 5.5 Write-Watch Granularity (4 KiB Guest vs 16 KiB Host)
- `mprotect` operates at `host_page_size()` (16 KiB = four 4 KiB Xbox 360 guest pages).
- Because `shared_memory_zero_copy = false` and `enable_host_buffer = false` for Turnip bring-up (Mesa lacks `VK_EXT_external_memory_host`), `writewatch_tracker` is the primary coherent upload tracker.
- `writewatch_tracker` maintains a lock-free `AtomicU64` dirty bitmap indexed by host page (`addr >> host_page_shift`; each `u64` covers 64 host pages = 1 MiB on a 16 KiB kernel). On write fault, `exception_bridge` sets the bit via ARMv8.1 LSE `fetch_or(..., Ordering::Release)`; before GPU upload, the Command Processor drains coalesced contiguous ranges via NEON/`trailing_zeros` scanning.

---

## 6. Failure Modes, Degraded Modes & Backpressure

| Subsystem | Failure / Stress Event | Required Behavior | Recovery Path |
|---|---|---|---|
| **Turnip Driver (`turnip_loader`)** | SHA-256 mismatch, Zip Slip entry, missing entry library (`vulkan.ad08xx.so`), or `vkCreateInstance` failure | Block load; **never** fall back silently to system `libvulkan.so` (`NG-5`). Emit `DriverLoadError`. | Auto-rollback to previous known-good driver (or bundled Turnip A8xx asset) and show Driver Manager banner (`FR-DRV-6`). |
| **Adreno 830 GMEM Glitches** | Visual corruption / write page faults in GMEM tiled mode | Expose `TU_DEBUG=sysmem` toggle in Driver Manager / per-game config applied by `turnip_loader` before `adrenotools_open_libvulkan`. | User toggles Sysmem Fallback Mode and relaunches title. |
| **W^X JIT (`page_size`)** | SELinux `EACCES`/`EPERM` on `rx_base` `mmap` | Abort title launch cleanly; never retry-loop or crash silently (`EC-3`). | Display actionable error with `errno` and offer diagnostic bundle export. |
| **Thermal Governor (`adpf_governor`)** | `AThermal_getThermalHeadroom` approaches 0.80 (T1) / 0.95 (T2) or rapid positive slope | Engage Tier 1 (shed HUD rate, deprioritize background cache flush, adjust ADPF hints) → Tier 2 (step FPS cap `30 → 24 → 20` with even pacing, cap worker threads). Hysteresis: exit T2 `< 0.85`, exit T1 `< 0.70`, min dwell 30 s (`FR-THM-4`). | Stepwise recovery one tier at a time; never terminate app (`EC-1`). If Thermal NDK API unavailable, degrade to frametime-only ADPF hints (`EC-13`). |
| **Audio (`audio_pipeline`)** | SPSC ring underrun or Bluetooth/wired route change | On underrun: apply 2 ms linear fade-out/fade-in to prevent pop (`FR-AUD-3`). On route disconnect: async rebuild of AAudio stream on pump thread, never blocking callback (`FR-AUD-4`). | Resync ring read/write pointers to emulation clock on stream restart. |
| **Pipeline Cache (`pipeline_cache_store`)** | Disk full / free space drops near 2 GiB floor, or crash mid-flush | Compute adaptive budget `min(4 GiB, max(0, free_bytes - 2 GiB))`. Evict LRU asynchronously. Flush via `.tmp` + `fsync` + atomic `rename`. On corrupt checksum: delete entry and recompile (`FR-PLC-4/5`). | Never stall render thread; if free space `< 2 GiB`, run memory-only with HUD notice. |
| **SAF / ISO Streaming (`saf_vfs`, `xex_iso_reader`)** | Truncated/corrupt ISO/GOD/XEX or revoked SAF URI permission | Return structured error per title; other library entries unaffected (`FR-LIB-6`). | Prompt user to re-grant folder permission or inspect unreadable reason. |
| **Rust Panic (`panic = "abort"`)** | Unexpected panic inside Rust | Prevented at FFI boundary by defensive checked arithmetic and `Result` propagation (`RK-12`); residual aborts symbolicated via archived split DWARF (`NFR-18`). | Export diagnostic bundle on next launch. |
