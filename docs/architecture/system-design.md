# System Design: Xenia Fold 7 APK

| Field | Value |
|---|---|
| Document | System & Component Architecture (Phase 1 deliverable) |
| Target Hardware | Samsung Galaxy Z Fold 7 — Snapdragon 8 Elite (SM8750-AC, Oryon Gen 2, ARMv8.7-A, **no SVE/SVE2**), Adreno 830 (12 MiB GMEM, chip_id `0x44050001`), `arm64-v8a`. The phone the build was run on (`SM-F966U`, Android 17) reports 4 KiB kernel pages; ELF segments are 16 KiB aligned and the runtime queries the page size. |
| Upstream Base | `has207/xenia-edge`, branch `edge`, pinned commit `8f8d7a3c70a388715e58161fdddbc98f921d0b8a` (see `adr/0001-upstream-base.md`) |
| Status | Design as built at milestone M4 |
| Source of Truth | `PRD.md` (v0.1, Gate 1 approved), `FIRM-EXECUTION-PLAN.md`, `UPSTREAM-AUDIT.md`, `adr/0011-emulator-host-and-vulkan-loader-baseline.md` |

---

## 1. Six-Layer Architecture

Xenia Core (`has207/xenia-edge` static libs, excluding desktop `xenia-app`/wxWidgets) remains in C++ with a minimal patch queue (`third_party/patches/xenia/`; its `README.md` lists the patches) to keep rebasing feasible (`NFR-17`). The core is compiled from source into `libxenia_android_core.so`; the source tree is not vendored in this repository. A C++ emulator host (`emulator-core/src/main/cpp/host/`, section 7) sits between the Rust runtime and the core: it plays the role of upstream's desktop app (window, audio system, input driver, title launch). All Android-specific runtime integration, concurrency-critical hot paths, storage/driver verification, and observability live in a 14-crate Rust Cargo workspace at `emulator-core/src/main/rust/` (`gpu_mem_pool` and `xenos_texture` are library-only and not linked into the runtime; ADR-0005 amendment 1). Every C++ Android glue file under `emulator-core/src/main/cpp/bridges/` is strictly capped at **< 200 LOC** (`GATE-C7`).

```mermaid
flowchart TB
  subgraph L6["Layer 6 — Android Shell (:app, Kotlin / Jetpack Compose)"]
    UI_LIB["Game Library & SAF Picker"]
    UI_DRV["Driver Manager (SHA-256 + ZIP Import + TU_DEBUG=sysmem)"]
    UI_POS["Posture Manager (WindowManager: Cover / Flat / Flex)"]
    UI_THM["Thermal Mode Toggle & Bypass-Charging Guide"]
    UI_INP["Controller Mapping (physical gamepads)"]
    UI_HUD["Telemetry HUD & Diagnostic Export"]
  end

  subgraph L5["Layer 5 — JNI / NDK Bridge (C++, 11 files, < 200 LOC per file)"]
    JNI_LIFE["lifecycle_jni.cpp (< 200 LOC)"]
    JNI_SURF["surface_jni.cpp (< 200 LOC)"]
    JNI_SAF["saf_fd_jni.cpp (< 200 LOC)"]
    JNI_INP["input_ndk_bridge.cpp (< 200 LOC)"]
  end

  subgraph L4["Layer 4 — Rust Android Runtime Workspace (12 linked crates + 2 library-only, emulator-core/src/main/rust/)"]
    RT["xenia-android-runtime (FFI Facade & Lifecycle)"]
    ADPF["adpf_governor (ADPF + Thermal Ladder)"]
    AUD["audio_pipeline (AAudio + SPSC Ring)"]
    SAF["saf_vfs (pread FD + memfd)"]
    XIR["xex_iso_reader (Zero-Copy Prefetch Ring)"]
    TUR["turnip_loader (SHA-256 + load-failure reasons + TU_DEBUG=sysmem)"]
    PS["page_size (sysconf + 16 KiB + 4.5 GiB & JIT memfd)"]
    EXB["exception_bridge (Async-Signal-Safe SIGSEGV Wrapper)"]
    WW["writewatch_tracker (LSE/NEON Dirty Bitmap)"]
    PCS["pipeline_cache_store (Adaptive 4 GiB LRU)"]
    IM["input_mapper (AInputEvent Merger + Curves)"]
    TEL["telemetry_ring (Lock-Free Ring Buffer)"]
  end

  subgraph L3["Layer 3 — C ABI Boundary (xenia_android_ffi.h, xenia_host.h)"]
    FFI_CXX["xe_rt_* facade down, xe_host_* into the host (Control, Config, SAF VFS, Driver, Lifecycle)"]
    FFI_C["#[repr(C)] extern C (Hot Path: Frame Present, Audio CB, SIGSEGV, WriteWatch, Telemetry)"]
  end

  subgraph L2["Layer 2 — Emulator Host + Xenia Core (C++, has207/xenia-edge @ 8f8d7a3c + patch queue)"]
    XE_HOST["Emulator host (cpp/host/): UI thread + Window, ImGuiDrawer, emulator thread, AudioSystem, InputDriver, pause worker"]
    XE_CPU["CPU: PPC -> HIR (VEC128 promo, DeadCRStore) -> A64Backend (x19=BackendCtx, x20=PPCContext*, x21=membase, x22-x28 alloc)"]
    XE_GPU["GPU: Command Processor, FBO-only Vulkan 1.4 + VK_KHR_dynamic_rendering, EndSubmissionIfGpuStarved (P7)"]
    XE_KRN["Kernel/HLE: xboxkrnl, xam, Boost.Context fibers, VFS, XMA2 (FFmpeg, P11)"]
  end

  subgraph L1["Layer 1 — Android OS / HAL (NDK r29, 4 KiB or 16 KiB kernel pages, No libvulkan.so DT_NEEDED)"]
    OS_SAF["Storage Access Framework (ParcelFileDescriptor)"]
    OS_AAU["AAudio Exclusive LowLatency"]
    OS_ADPF["APerformanceHint + AThermal APIs"]
    OS_MEM["memfd_create (4.5 GiB sparse guest + dual-mapped RW/RX JIT)"]
    OS_VK["System Vulkan loader libvulkan.so (dlopen at run time; device driver)"]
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

  FFI_CXX --> XE_HOST
  FFI_C --> XE_HOST
  XE_HOST --> XE_KRN
  XE_HOST --> XE_GPU
  XE_HOST --> XE_CPU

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
| **Mid-Frame Submission** | `vulkan_mid_frame_submission_draws = 1300` (the shipped profile sets 1312) | Not a cvar upstream; edge hard-codes `kMinDraws=128`/`kDrawsPerCheck=16`/`kMaxQueuedSubmissions=1` in `EndSubmissionIfGpuStarved()`. **Patch P7 (~10 LOC)** exposes `vulkan_mid_frame_submission_draws`. |
| **Inline `CNTVCT_EL0` Clock** | Unconditional `× 125/48` | Present in edge (`clock_no_scaling && clock_source_raw`); **guarded on `CNTFRQ_EL0 == 19.2 MHz`** at emit time (50 MHz guest / `CNTFRQ_EL0`), falling back to helper call if Oryon reports another frequency. |
| **Adreno 830 GMEM Glitches** | Assumed GMEM always clean | Community Turnip A830 reports GMEM write page faults; **`turnip_loader` exposes a `TU_DEBUG=sysmem` fallback toggle** prior to driver load. |
| **`exception_bridge` Scope** | Full SIGSEGV decoder in Rust | Upstream `exception_handler_posix.cc` already decodes ARM64 `esr_context` (WnR); **Rust `exception_bridge` wraps/installs the async-signal-safe trampoline and routes dirty-page marks to `writewatch_tracker`** instead of duplicating ESR decoding. |

---

## 3. Data Flow & Runtime Lifecycle

### 3.1 Boot, Driver Load, Title Hand-Over, and Frame Loop

```mermaid
sequenceDiagram
  autonumber
  participant App as :app (Compose / Activity)
  participant RT as xenia-android-runtime (xe_rt_*)
  participant TUR as turnip_loader
  participant HOST as Emulator host (xe_host_*)
  participant XE as Xenia Core (xenia-edge A64 + Vulkan CP)
  participant TEL as telemetry_ring / adpf_governor

  App->>RT: xe_rt_init(app_dir, ...)
  RT->>RT: page_size query; TU_DEBUG=sysmem exported once when the switch is on
  RT->>HOST: xe_host_start(<filesDir>/xenia, <cacheDir>/xenia)
  HOST->>HOST: start UI thread (WindowedAppContext), pause worker
  App->>RT: xe_rt_update_surface(ANativeWindow)
  RT->>HOST: xe_host_set_surface(window, w, h)
  App->>RT: xe_rt_launch_title(uri_key, base_profile_toml)
  RT->>RT: resolve key: host path, or duplicate the SAF descriptor -> /proc/self/fd/N
  RT->>HOST: xe_host_launch(path, toml)
  HOST->>HOST: validate TOML, write xenia-edge.config.toml, start emulator thread
  HOST->>RT: xe_vulkan_get_injected_handle() (Patch P1)
  RT-->>HOST: system loader handle (dlopen libvulkan.so)
  HOST->>XE: config::SetupConfig, LoadGameConfigForFile, Emulator::Setup, SetupSubsystems
  HOST->>XE: LaunchPath(path)  (P15: descriptor paths are duplicated, not opened)
  XE-->>HOST: status; BOOTING -> RUNNING, or FAILED with a readable error
  HOST->>HOST: acquire thermal manager (headroom polling only)

  loop Every 500 ms on the host UI thread
    HOST->>TEL: xe_rt_on_frame_presented(FrameMetrics) [one batched call, window averages]
    TEL->>TEL: lock-free ring push, governor update
    TEL-->>HOST: FramePacingTarget (target_fps, thermal tier)
    HOST->>XE: framerate_limit = min(profile limit, target) while tier > Cool
    HOST->>HOST: ANativeWindow_setFrameRate vote
  end
```

`xe_rt_core_status()` returns `(core linked ? 0x100 : 0) | XeHostState`; the app polls it every 250 ms while the activity is at least STARTED.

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
    Lower half: HUD (user-toggleable); input comes from a physical gamepad
    Audio & emulation loop continue uninterrupted
  end note
```

---

## 4. Threading & Synchronization Model

### 4.1 Thread Classes

| Thread Class | Count | Owner | Scheduling / Priority | Allowed Synchronization | Forbidden Operations |
|---|---|---|---|---|---|
| **UI / Main Thread** | 1 | Android / Compose (`:app`) | Default UI + `Choreographer` | Atomic snapshot reads from `telemetry_ring`, non-blocking `xe_rt_*` control calls (the status word is polled every 250 ms) | Blocking on emulation, disk I/O, Vulkan calls, or locks held by emulation threads |
| **Guest CPU / Fiber Threads** | Created by the title | Xenia Core (`xenia-edge` Boost.Context fibers) | Not in an ADPF hint session (the host starts the thermal manager with headroom polling only) | Guest sync primitives, lock-free `writewatch_tracker` atomics, lock-free `telemetry_ring` push | Heap alloc in signal handler, JVM/JNI calls |
| **JIT Emitter / Code Cache** | Inline on Guest CPU thread (per-block mutex) | Xenia Core + `page_size` | Same as Guest CPU | Single `code_cache_write_mutex` protecting RW alias bump allocator | Concurrent RW writes without fence + `FlushCodeRange` on RW and RX aliases |
| **GPU Command Processor / Present** | 1 | Xenia Core Vulkan CP | Not in an ADPF hint session | `pipeline_cache_store` lock-free read / non-blocking flush queue, `writewatch_tracker` range drain | Blocking disk I/O (`FR-PLC-2`), JVM/JNI calls, per-draw FFI crossings (`NG-10`) |
| **AAudio Real-Time Callback** | 1 | Android AAudio | `SCHED_FIFO` / Real-Time audio | Lock-free SPSC ring consumer (`Acquire`/`Release` atomics only) | **Zero** mutexes, **zero** heap allocs, **zero** syscalls, **zero** logging (`FR-AUD-2`) |
| **Host UI Thread** | 1 | Emulator host (`host.cc`, `host_ui.cc`) | Default | Pumps the `WindowedAppContext`; every 500 ms runs the tick (telemetry report, governor target, frame limit, display-rate vote); owns the `Window`, the `ImGuiDrawer` and the presenter wiring | Blocking on the guest |
| **Emulator Thread** | 1 per launch attempt | Emulator host | Default | Runs `Emulator::Setup`, `SetupSubsystems` and `LaunchPath`, then ends; failures are published through the host state and `xe_host_last_error` | JNI calls |
| **Pause Worker** | 1 | Emulator host | Default | Mutes audio, suspends and resumes every fiber-backed guest thread through the guest scheduler, then reports PAUSED or RUNNING | Being waited on by `xe_host_set_paused`, which returns at once |
| **Title Watcher** | 1, after the title is RUNNING | Emulator host | Default | `Emulator::WaitUntilExit()`; the title's main thread ending by any other path ends the title | Anything else |
| **Host Audio Pacing Thread** | 1 per audio driver | Emulator host (`host_audio.cc`) | Default | Releases the guest audio semaphore at the guest frame period (`16000/3 µs`, ~5.333 ms) when the AAudio output makes no progress | Blocking the AAudio callback |
| **Background Utility Threads** | Per crate, when used | Rust Runtime | Low / Background priority | `pipeline_cache_store` async zstd + atomic-rename flusher (the store is not connected to the core); `xex_iso_reader` is a library crate with no thread of its own. Thermal headroom is polled by the host UI tick every 500 ms, not by a Rust thread | Taking any hot-path lock |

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
- **Runtime Page Size:** Never hardcode `4096` or `0x1000` for host allocation, protection, guard pages, or write-watch stride (`NG-6`, `EC-2`). Always query `page_size::host_page_size()` (`sysconf(_SC_PAGESIZE)`: 4,096 bytes on the Galaxy Z Fold 7 the build was run on, 16,384 bytes on a 16 KiB kernel).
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
| **Vulkan driver (`turnip_loader`, loader baseline)** | Driver library cannot be loaded (linker message), does not export `vkGetInstanceProcAddr`, SHA-256 mismatch, Zip Slip entry, or missing entry library | Refuse the driver with the matching status (`XE_STATUS_DRIVER_SHA_MISMATCH`, `XE_STATUS_DRIVER_ZIP_UNSAFE`, `XE_STATUS_DRIVER_ELF_INVALID`, or `XE_STATUS_DRIVER_LOAD_FAILED` when the library cannot be loaded or does not export `vkGetInstanceProcAddr`) and a reason naming the cause; the Android system loader (`dlopen("libvulkan.so")`, never a `DT_NEEDED` entry) stays active. The Driver Manager shows `Driver not loaded (<reason>); the device's own Vulkan driver stays in use`. The system loader is the stated baseline, never a silent substitute (`NG-5`, ADR-0011). | Choose another driver, or keep the stock one. The bundled Turnip package is a Mesa HAL module that exports only `HMI`; it needs a hooked loader (libadrenotools), which is not in the tree, so it cannot be activated. |
| **Adreno 830 GMEM Glitches** | Visual corruption / write page faults in GMEM tiled mode | `TU_DEBUG=sysmem` is exported once at `xe_rt_init` when the Driver Manager's sysmem switch is on, so a changed switch applies at the next app start. It affects only a loaded Turnip driver, which cannot be loaded at this milestone. | Toggle the switch and restart the app. |
| **W^X JIT (`page_size`)** | SELinux `EACCES`/`EPERM` on `rx_base` `mmap` | Abort title launch cleanly; never retry-loop or crash silently (`EC-3`). | Display actionable error with `errno` and offer diagnostic bundle export. |
| **Thermal Governor (`adpf_governor`)** | `AThermal_getThermalHeadroom` approaches 0.80 (T1) / 0.95 (T2) or rapid positive slope | The governor's base target is 60 fps. Tier 1 (Warm, entered at 0.80 headroom) targets `min(base, 24)` fps; Tier 2 (Throttled, entered at 0.95) targets `min(base, 20)` fps. Hysteresis: exit T2 `< 0.85`, exit T1 `< 0.70`, 30 s dwell per change; Thermal Mode shifts every threshold 0.10 earlier. The host applies the target to `framerate_limit` only while the tier is above Cool (section 7.6). | Stepwise recovery one tier at a time; never terminate app (`EC-1`). On the measured phone the headroom is `(skin temperature - 15) / 30`, so Tier 1 entry is 39.0 C and Tier 2 entry is 43.5 C. The 24 and 20 FPS caps were observed on the phone for one title; threshold calibration across conditions is unverified. |
| **Audio (`audio_pipeline`)** | SPSC ring underrun or Bluetooth/wired route change | On underrun: apply 2 ms linear fade-out/fade-in to prevent pop (`FR-AUD-3`). On route disconnect: async rebuild of AAudio stream on pump thread, never blocking callback (`FR-AUD-4`). | Resync ring read/write pointers to emulation clock on stream restart. |
| **Pipeline Cache (`pipeline_cache_store`, not connected to the core)** | Disk full / free space drops near 2 GiB floor, or crash mid-flush | Compute adaptive budget `min(4 GiB, max(0, free_bytes - 2 GiB))`. Evict LRU asynchronously. Flush via `.tmp` + `fsync` + atomic `rename`. On corrupt checksum: delete entry and recompile (`FR-PLC-4/5`). | Never stall render thread; if free space `< 2 GiB`, run memory-only with HUD notice. |
| **SAF / ISO Streaming (`saf_vfs`, `xex_iso_reader`)** | Truncated/corrupt ISO/GOD/XEX or revoked SAF URI permission | Return structured error per title; other library entries unaffected (`FR-LIB-6`). | Prompt user to re-grant folder permission or inspect unreadable reason. |
| **Rust Panic (`panic = "abort"`)** | Unexpected panic inside Rust | Prevented at FFI boundary by defensive checked arithmetic and `Result` propagation (`RK-12`); residual aborts symbolicated via archived split DWARF (`NFR-18`). | Export diagnostic bundle on next launch. |

---

## 7. Emulator Host Layer (C++, ADR-0011)

`emulator-core/src/main/cpp/host/` implements the C ABI in `emulator-core/src/main/cpp/include/xenia_host.h` and plays the role of upstream's desktop application. It makes no JNI calls and installs no signal handlers (upstream owns SIGSEGV, SIGBUS, SIGILL and SIGTRAP). The Rust runtime stays the app's only entry point (`xe_rt_*`): it resolves the title, owns the last error and the pacing policy, and calls the host through `xe_host_*`. The host calls back into the runtime for audio, input, frame pacing, the Vulkan loader handle and the guest memory file. Decision and alternatives: `adr/0011-emulator-host-and-vulkan-loader-baseline.md`; commands and results recorded on the build host: `m4-verification.md`.

### 7.1 C ABI

| Function | Behavior |
|---|---|
| `xe_host_is_linked()` | 1 when the Xenia core is linked into the library, else 0 |
| `xe_host_start(storage_root, cache_root)` | One-time, idempotent setup: base init, storage roots, host UI thread, pause worker |
| `xe_host_set_surface(window, w, h)` | Attaches or (NULL) detaches the `ANativeWindow`; blocks until the UI thread applied it; the host keeps its own reference |
| `xe_host_launch(path, config_toml)` | Validates the TOML (`XE_STATUS_INVALID_ARG` plus a readable error), writes it to `<storage_root>/xenia-edge.config.toml`, starts the emulator thread and returns; `XE_STATUS_ALREADY_INITIALIZED` while a title runs |
| `xe_host_set_paused(paused)` | Records the request and returns at once; `XE_STATUS_OK` in RUNNING or PAUSED, `XE_STATUS_NOT_INITIALIZED` otherwise (including BOOTING) |
| `xe_host_stop()` | `XE_STATUS_OK` when nothing reached the guest, `XE_STATUS_RESTART_REQUIRED` once a guest has started |
| `xe_host_get_stats(out)` | `XeHostStats`: frame count, `fps_milli`, title ID, state |
| `xe_host_last_error(buf, cap)` | The last launch or setup error as UTF-8; returns the full length |

`XeHostState` values: IDLE 0, BOOTING 1, RUNNING 2, PAUSED 3, STOPPING 4, FAILED 5. They and the `XE_STATUS` values are part of the C ABI and are never renumbered. Without an upstream tree the library builds with `host/host_stub.cc`, and every host call returns `XE_STATUS_CORE_NOT_LINKED` (-18).

### 7.2 Parts

| File | Part |
|---|---|
| `host/host.cc` | Lifecycle state, the host UI thread, the emulator thread, launch and failure handling, the 500 ms tick, the pause worker, the title watcher, the `xe_host_*` entry points |
| `host/host_ui.cc`, `host_ui.h` | `HostAppContext` (the UI loop) and `HostWindow`, a `ui::Window` over the app's `ANativeWindow`, including the display-rate vote |
| `host/host_audio.cc`, `host_audio.h` | `RustAudioSystem` and `RustAudioDriver`, which feed the Rust audio pipeline (AAudio only); there is no upstream audio patch |
| `host/host_input.cc`, `host_input.h` | `AndroidInputDriver`, which reads the Rust input mapper (physical gamepads only) |
| `host/host_stub.cc` | The not-linked implementation |

The emulator needs a display window, a running UI loop and an `ImGuiDrawer` (guest message boxes, the storage device selector, sign-in UI and toasts draw over the game). The host forwards no touch input to them, so a gamepad answers guest dialogs. The host registers the listeners upstream's own front end registers (`on_launch`, `on_title_closing`, `on_before_shutdown`, `on_relaunch_failed`, `on_exit`), so a title that launches another title keeps a presenter.

### 7.3 Launch, status, pause, stop and failure

- **Launch.** The emulator thread checks that the Vulkan loader handle and its entry points exist, loads the base profile and the title's preset (`config/<TITLEID>.config.toml`, via upstream's `config::LoadGameConfigForFile`) before any cvar is read, runs `Emulator::Setup` and `SetupSubsystems` (Vulkan graphics system, `RustAudioSystem`, `AndroidInputDriver`), attaches the presenter to the window, then calls `LaunchPath`. BOOTING becomes RUNNING when it succeeds.
- **Status.** `xe_rt_core_status() = (core linked ? 0x100 : 0) | XeHostState`; the app polls it every 250 ms while the activity is at least STARTED.
- **Failure.** A launch that fails before the guest starts leaves the state FAILED with a readable error and leaves the process usable for the next launch. Examples of the error text: `Launching the title failed: the file is not a disc image, package or executable the emulator can launch (status C00000BB)` and `Launching the title failed: the title's executable is missing or could not be loaded (status C0000225)`. Upstream paths that would end the process (`xe::FatalError`, an unparsable TOML, an out-of-range internal resolution) are checked first and become launch failures.
- **Pause.** `xe_host_set_paused` returns at once. The pause worker mutes audio, suspends every fiber-backed guest thread at a safepoint through the core's cooperative guest scheduler, and only then reports PAUSED; resume releases exactly those threads. Guest time is the raw host clock (`clock_no_scaling = true`), so a resumed title sees the elapsed time. Threads the host owns (GPU command processor, audio worker, scheduler dispatch thread) stay alive and wait for work. A guest thread that never reaches a safepoint keeps the request pending and the state stays RUNNING. The app pauses when the activity stops and when the Play destination is left, and remembers a pause requested while the title boots.
- **Stop.** One title per process. `xe_host_stop` returns `XE_STATUS_RESTART_REQUIRED` once a guest has started, and the app restarts its own process. A stop requested while a launch is still booting makes the launch back out and ends in IDLE.
- **Title ends by itself.** The exit callbacks (and the title watcher, when the main thread ends otherwise) move the state to STOPPING with a reason (`The title exited`, `The title ended`, `The next title could not be launched`) that the app shows next to the Stop control. Upstream's `std::quick_exit` is not reached.

### 7.4 Vulkan loader baseline

`xe_vulkan_get_injected_handle()` (patch P1) returns the Android system loader, opened at run time by the Rust runtime with `dlopen("libvulkan.so")`. `libvulkan.so` is never a `DT_NEEDED` entry of `libxenia_android_core.so`. A driver library that cannot be loaded, or that does not export `vkGetInstanceProcAddr`, is refused with `XE_STATUS_DRIVER_LOAD_FAILED` and a reason (for a failed load, the linker's own message); the system loader stays active. The bundled Turnip package is a Mesa HAL module that exports only `HMI`, so it needs a hooked loader (libadrenotools), which is not in the tree; the stock driver stays in use. The Driver Manager shows a "Vulkan driver in use" card, marks the chosen entry "Selected" (never "Active"), and reports the reason after "Use and test". Enabling Turnip is an owner decision. Dynamic dependencies of the core-linked library: `libaaudio.so`, `libandroid.so`, `liblog.so`, `libdl.so`, `libm.so`, `libnativewindow.so`, `libc.so`. The C++ runtime is linked statically (`-DANDROID_STL=c++_static`); the APK does not contain `libc++_shared.so`.

### 7.5 How a title reaches the core

- **Real path.** A title in the app's own games folder (`getExternalFilesDir("games")`: `.iso`, `.xex`, and extensionless Games on Demand or Arcade packages recognised by their first four bytes `LIVE`, `PIRS`, `CON `) is passed to the core as its path.
- **Storage Access Framework descriptor.** A document in a folder picked through the Storage Access Framework (`.iso` only) arrives as `/proc/self/fd/<fd>`. The Rust runtime duplicates the descriptor at launch and keeps the duplicate until the next launch or shutdown. Android refuses to open a provider's document a second time by path, so patch P15 makes `OpenFile` and `MappedMemory::Open` duplicate the descriptor behind such a path instead of opening it. The duplicates share one file position, so one sequential stream can read such a title at a time; a memory-mapped disc image does not depend on the position. A loose `.xex` or a package reads sibling files, which a descriptor cannot provide, so those are offered only from the app's own folder.
- **Configuration.** The app passes the base profile as TOML text (`app/src/main/assets/profiles/xenia-canary.config.toml`); there is no TOML parser in Rust or Kotlin, and the host only checks that it parses. Per-title presets (`assets/profiles/games/<TITLEID>.toml`) are copied to `<filesDir>/xenia/config/` only when absent, so user edits survive. Presets are settings, not test results.

### 7.6 Pacing

- **Frame limit.** The governor's base target is 60 fps (`FPS_LADDER` 60/40/30/24/20, the divisors of 120 Hz). On each 500 ms tick the host sets upstream's `framerate_limit` to `min(profile limit, governor target)` only while the thermal tier is above Cool, and restores the profile's own limit (0 is unlimited) at Cool. `framerate_limit` throttles presentation in the GPU command processor; guest vblank timing is unchanged.
- **Thermal.** When a title reaches RUNNING the host acquires the thermal manager (`xe_adpf_ndk_start(nullptr, 0, 0)`: headroom polling, no performance hint session) and polls headroom every 500 ms. Tier thresholds and dwell are in section 6.
- **Display-rate vote.** The host votes for the rate the title presents at with `ANativeWindow_setFrameRate` (60, the console's video output rate, or the active frame limit), so the 120 Hz panel can settle on an exact multiple. It is a hint to the compositor.
- **Telemetry.** About twice a second the host reports window averages to the telemetry ring (`xe_rt_on_frame_presented`); the frame time is the window's average, `cpu_work_ns` carries that same average and `gpu_work_ns` is 0; CPU and GPU times are not measured separately.

### 7.7 Not implemented, not verified

- No on-screen touch controller (PRD `FR-INP-6`, priority P2); physical gamepads only (USB or Bluetooth).
- No rumble; no Xbox music player (XMP) audio.
- The pipeline cache store (`xe_pcs_*`) is not connected to the core; upstream keeps its own shader storage under the cache directory.
- The release build was run on a Galaxy Z Fold 7 with one disc image (title ID `4156084E`) on the phone's own Vulkan driver. Unverified on a device: other titles, the custom-driver (Turnip) path, save and load, sessions beyond about 40 minutes, hinge postures, audio quality, battery-power behavior, and any benchmark-grade framerate.
