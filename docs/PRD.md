# PRD: Xenia Fold 7 APK

| Field | Value |
|---|---|
| Document | Product Requirements Document (Phase 0 deliverable) |
| Version | 0.1 (draft for Gate 1) |
| Date | 2026-12-20 |
| Author | Product Manager (requirements) |
| Audience | Engineering Director, Principal Systems Architect, Claude Fable (implementation agent), QA Evaluator, Code Reviewer, AppSec Engineer |
| Source of truth | `FIRM-EXECUTION-PLAN.md` (this directory). Referred to below as "the Plan". |
| Status | **Plan Mode, awaiting GATE-H1 (human approval).** No architecture or coding starts until approved. |

### How to read this document

- Every requirement has a stable ID. IDs are never reused. Cite them in worktree briefs, PR titles and test names.
- **Source tags.** [PLAN] means the Plan states it explicitly. [PM] means the PM proposes it as a default because the Plan is silent; these are decisions the Architect or the human may overrule at Gate 1/Gate 2. Numeric thresholds tagged [PM] are starting points to be calibrated on a physical device, not facts.
- Priority: **P0** = required for the Gate 3 release candidate, **P1** = required for 1.0 unless descoped at Gate 3, **P2** = nice to have.

---

## 1. Header & Executive Summary

### 1.1 Overview

Xenia Fold 7 APK is a clean hybrid C++/Rust Xbox 360 emulator packaged as an Android APK for one device family first: the **Samsung Galaxy Z Fold 7** (Snapdragon 8 Elite / SM8750-AC, Adreno 830, Android, **arm64-v8a**). It runs retail Xbox 360 titles through high-level emulation (HLE) of the kernel and system (`xboxkrnl` / `xam`), with no BIOS or NAND dump required. [PLAN]

The product bet: a foldable owner can pick a game folder, load a title, and get **30 FPS sustained while the device is cool** and **graceful degradation when it is warm**, with the experience adapting cleanly across the Fold's three postures. A user-facing Thermal Mode, a closed-loop thermal governor, low-latency native audio and a verified Mesa Turnip A8xx driver are what make that sustainable on a phone.

### 1.2 Hardware target

| Item | Value | Source |
|---|---|---|
| Device | Samsung Galaxy Z Fold 7 | PLAN |
| SoC / CPU | Snapdragon 8 Elite, SM8750-AC (Oryon Gen 2), ARMv8.7-A safe feature set: `+crc,+dotprod,+fp16,+lse`, **no SVE/SVE2** | PLAN |
| GPU | Adreno 830, Mesa Turnip A8xx driver, Vulkan 1.4 bring-up, 12 MB GMEM | PLAN |
| ABI | arm64-v8a only | PLAN |
| Page size | Code must be page-size agnostic (queried at runtime) and built 16 KB aligned. The tested phone (SM-F966U) uses a 4 KB kernel page size. | PLAN |
| Toolchain | NDK r29, Gradle + CMake + Cargo (`cargo-ndk`), Jetpack Compose UI | PLAN |

### 1.3 Architecture in one paragraph

Six layers. **Xenia Core** (PPC frontend, HIR, `xbyak_aarch64` A64 emitter, Vulkan command processor, `xboxkrnl`/`xam` HLE) stays in **C++**. Every Android runtime layer and every safety- or concurrency-critical hot path moves into one **Cargo workspace** at `emulator-core/src/main/rust/`, exposed over a thin, batched `cxx` / `#[repr(C)]` boundary. Android C++ bridges are each **under 200 LOC**. The UI is Kotlin / Jetpack Compose in `:app` (Layer 6). [PLAN]

### 1.4 Delivery model

**Claude Fable** is the implementation agent. It works one bounded milestone at a time on an isolated worktree (`fable/<milestone>-<slug>`), against specs, FFI contracts, LOC caps and automated checks. It never signs off on its own work; QA Evaluator, Code Reviewer and AppSec Engineer verify independently. Four human gates (GATE-H1 to GATE-H4) control progress. [PLAN]

### 1.5 Success definition (summary)

1. A user with a Fold 7 and legally owned game files can install the APK, import a driver, pick a folder, and boot a priority title. (FR-LIB, FR-DRV)
2. The cool-device sustained rate is 30 FPS with no audio dropouts, and warm-device behaviour degrades in steps rather than collapsing. (NFR-1 to NFR-4)
3. Fold, unfold and Flex transitions never crash or lose game state. (FR-FOLD, EC-6)
4. Every engineering gate in section 8 is green, with proof attached, before Gate 3. (GATE-C1 to GATE-C10)

---

## 2. Goals & Explicit Non-Goals

### 2.1 Goals

| ID | Goal | Pri | Source |
|---|---|---|---|
| G-1 | **Fold 7 first.** Ship a working arm64-v8a APK for the Galaxy Z Fold 7 before considering any other device. | P0 | PLAN |
| G-2 | **Retail Xbox 360 titles via HLE.** Boot and run retail titles with no BIOS or NAND. First bootable-title proof: Ninja Gaiden 2 (M4). | P0 | PLAN |
| G-3 | **Rust-first optimization architecture.** Implement the twelve crates in section 4.2 in one Cargo workspace; keep only Xenia Core and thin bridges in C++. | P0 | PLAN |
| G-4 | **Thermal sustainability.** 30 FPS sustained when cool, graceful ADPF/Thermal API ladder when warm, no thermal cliff at 38–43 °C skin temperature. | P0 | PLAN |
| G-5 | **Low-latency audio.** Native Exclusive LowLatency AAudio/Oboe with an XMA2 pump and Bluetooth reconnect, with zero Java `AudioTrack`. | P0 | PLAN |
| G-6 | **Foldable-native UX.** First-class Cover, Unfolded Flat and Half-opened Flex postures with a pre-rotation presenter blit. | P0 | PLAN |
| G-7 | **Verified driver loading.** In-app Driver Manager with SHA-256-verified Turnip A8xx packages, loaded rootless in an isolated linker namespace. | P0 | PLAN |
| G-8 | **Per-game tuning.** Shipped per-game profiles for Ninja Gaiden 2 (`544307D5`), Fable II (`4D5307F1`), Forza, and Gears / Crysis / Halo Reach. | P1 | PLAN |
| G-9 | **No shader hitching.** A persistent 4 GiB LRU `VkPipelineCache` plus SPIR-V blob store that never stalls the render thread. | P1 | PLAN |
| G-10 | **Neat, auditable, optimized code.** Every commit passes the automated gates in section 8 (clippy, miri, 16 KB ELF, zero-SVE, no `libvulkan.so` link, < 200 LOC bridges, clean build); release builds use fat LTO and PGO. | P0 | PLAN |
| G-11 | **Reproducible, deterministic release.** One reproducible build container and a deterministic signed arm64-v8a APK with archived split symbols. | P0 | PLAN |
| G-12 | **Observable.** Lock-free telemetry feeds the governor, an optional HUD and benchmark CSV/JSON dumps. | P1 | PLAN |

### 2.2 Explicit Non-Goals

| ID | Non-goal | Source |
|---|---|---|
| NG-1 | **No BIOS or NAND required.** The product relies on HLE only and must not ask the user for console firmware. | PLAN (HLE) / brief |
| NG-2 | **No copyrighted content bundled.** No game ROMs, ISOs, GOD packages, XEX files, console keys or firmware in the APK, repo, CI or test fixtures. Test fixtures must be synthetic or user-supplied locally. | brief |
| NG-3 | **No SVE or SVE2 instructions** anywhere (Rust, C++, or linked prebuilts), enforced by binary audit. | PLAN |
| NG-4 | **No Java/Kotlin `AudioTrack`.** All audio output is native AAudio/Oboe. | PLAN |
| NG-5 | **No direct `libvulkan.so` linkage.** The emulator builds with `VK_NO_PROTOTYPES=1` and obtains Vulkan only through a run-time loader handle (libadrenotools is not in the tree; the Rust runtime opens the Android system loader, ADR-0011). | PLAN |
| NG-6 | **No 4 KB page-size assumptions.** All alignment, mapping and guard logic is page-size agnostic via the `page_size` crate. | PLAN |
| NG-7 | **No non-arm64-v8a targets.** No x86, x86_64 or 32-bit ARM Android builds in scope. | PM (implied by "arm64-v8a only") |
| NG-8 | **No Xbox Live / online multiplayer** services. | PM |
| NG-9 | **No other devices as acceptance targets** in v1. Other arm64 Android phones may work but are not tested or supported. | PM (implied by G-1) |
| NG-10 | **No per-draw or per-instruction FFI crossings.** The FFI boundary is batched. | PLAN |
| NG-11 | **No unsupervised implementation.** Claude Fable output is never self-approved. | PLAN |
| NG-12 | **No telemetry leaves the device.** Diagnostics are local and user-exported only. | PM (see NFR-14) |
| NG-13 | **No Play Store distribution decision in this PRD.** Sideload is the baseline; store policy fit (notably emulators and JIT) is an open question. | PM (see OQ-4, RK-9) |
| NG-14 | **No rooted-device features.** Turnip loads rootless. | PLAN |

---

## 3. Personas

| ID | Persona | Description | Primary needs |
|---|---|---|---|
| P-1 | **Fold 7 Owner / Enthusiast Gamer** ("Maya") | Owns a Galaxy Z Fold 7 and legally owned Xbox 360 discs or dumps. Not a developer. Plays on the unfolded main display, sometimes on the cover screen, sometimes half-folded on a table. | Easy folder picking, titles that boot with sane defaults, smooth fold transitions, a phone that doesn't overheat, no audio crackle, controller that just works. |
| P-2 | **Hardware / Driver Power User** ("Dev") | Experienced with emulators and Turnip builds. Imports community drivers, tunes configs, reads frametime graphs. | Driver import and selection with clear verification status, safe rollback, per-game overrides, HUD metrics, log export. |
| P-3 | **Implementation & QA Agent** ("Fable & the firm") | Claude Fable plus QA Evaluator, Code Reviewer, AppSec Engineer, Backend/Frontend/DevOps. | Unambiguous testable requirements, stable IDs, hard contracts, automated gates with deterministic pass/fail, device-proof requirements. |
| P-4 | **Release / Compliance Reviewer** ("Riley") | Human approver at Gate 3/4 and the AppSec Engineer. | Evidence that nothing copyrighted ships, signing hygiene, dependency CVE status, SELinux and SAF scoping, reproducible build proof. |

---

## 4. System & Architecture Scope

### 4.1 Layering

[PLAN] gives a six-layer architecture. Layer numbers below use the Plan's ownership statements (Layer 6 = `:app` Kotlin/Compose; Layers 3–5 = native integration owned by Backend). The exact layer 1–2 split is an Architect decision for Phase 1; this PRD only fixes the scope boundary.

| Scope | Language | Contents |
|---|---|---|
| Xenia Core | C++ | PPC frontend, HIR, `xbyak_aarch64` A64 emitter, `A64Backend` (`x19` = A64BackendContext, `x20` = PPCContext*, `x21` = membase), Vulkan command processor and FBO path, `xboxkrnl`/`xam` HLE |
| Thin Android bridges | C++ (< 200 LOC each) | Glue between Xenia Core and the Rust workspace; no logic that can live in Rust |
| Rust workspace | Rust | Twelve crates (4.2) at `emulator-core/src/main/rust/`, built with `cargo-ndk` |
| Android shell | Kotlin / Compose | `:app`: library, SAF picker, Driver Manager, postures, Thermal Mode, controller UI, HUD |
| Build | Gradle + CMake + Cargo | Two Gradle modules `:app` + `:emulator-core`; NDK r29; `useLegacyPackaging = true` |

### 4.2 Rust crates

| # | Crate | Responsibility | Tied FRs |
|---|---|---|---|
| 1 | `xenia-android-runtime` | Top-level `cxx`/C FFI facade; lifecycle; panic-free error codes; batched frame/event calls | all |
| 2 | `adpf_governor` | Closed-loop ADPF plus `AThermal_getThermalHeadroom` (1 Hz poll); two-tier thermal ladder; zero-alloc state machine | FR-THM |
| 3 | `audio_pipeline` | Exclusive LowLatency AAudio/Oboe; 16000/3 µs XMA2 pump; lock-free SPSC ring; underrun fade; Bluetooth reconnect | FR-AUD |
| 4 | `saf_vfs` | SAF document tree to `pread` file descriptors; `memfd` wrappers; no JVM byte-array copies over JNI | FR-LIB |
| 5 | `turnip_loader` | SHA-256 verify of driver ZIP; private extract; sealed-`memfd` load in a `sphal`-parented linker namespace; libadrenotools (`adrenotools_open_libvulkan`) is not in the tree | FR-DRV |
| 6 | `page_size` | Runtime `sysconf(_SC_PAGESIZE)`; 16 KB alignment helpers; dual-mapped W^X `memfd` helpers | NFR, EC-2, EC-3 |
| 7 | `exception_bridge` | Async-signal-safe `SIGSEGV` trampoline into C++ MMIO/writewatch; minimal audited `unsafe` | EC-2 |
| 8 | `writewatch_tracker` | Lock-free dirty-page bitmap; coalesced dirty-range merger for GPU uploads (LSE atomics, NEON bit-scan) | EC-2, NFR-3 |
| 9 | `pipeline_cache_store` | 4 GiB LRU `VkPipelineCache` and SPIR-V blob store (`mmap`, `xxh3`, `zstd`, atomic rename, background flush thread) | FR-PLC |
| 10 | `xex_iso_reader` | Zero-copy `pread` plus read-ahead prefetch ring for ISO/GOD/XEX streaming over SAF FDs | FR-LIB |
| 11 | `input_mapper` | Native `AInputEvent` merger (`AXIS_*TRIGGER`, `AXIS_*BRAKE/GAS`); deadzone curves; haptics | FR-INP |
| 12 | `telemetry_ring` | Lock-free ring for frame time, CPU/GPU work duration, thermal headroom, GMEM/FBO counters, JIT cache usage | FR-TEL |

Compiler and linker baseline [PLAN]: Rust flags `-C target-feature=+crc,+dotprod,+fp16,+lse,-sve,-sve2` and linker args `-z max-page-size=16384 -z common-page-size=16384`. Release profile: `opt-level=3`, `lto="fat"` (`"thin"` for dev), `codegen-units=1`, `panic="abort"`, `strip="symbols"` with split DWARF preserved for symbolication. Cross-language ThinLTO (align NDK r29 Clang LLVM with `rustc` LLVM) is attempted in the Phase 2 optimization pass and falls back to a batched C ABI if versions diverge. PGO uses representative 60-second traces (GTA IV, RDR, Forza, Halo Reach, Ninja Gaiden 2).

FFI hygiene [PLAN]: `#![deny(unsafe_op_in_unsafe_fn)]`; every `unsafe` block carries a one-line `// SAFETY:` comment and a unit test where feasible.

### 4.3 Memory and JIT scope (for context; designed in Phase 1)

512 MiB `memfd` physical aliases; guest region `0xE0000000` mapped at offset 0 with a `+0x1000` offset in the A64 emitter; dual-mapped RW/RX `memfd` code cache with `__builtin___clear_cache`; `AHardwareBuffer` zero-copy path with `writewatch_tracker` fallback. GPU settings called out in the Plan: `render_target_path_vulkan = "fbo"`, 1× scale for the 10 MiB eDRAM in 12 MB GMEM, `vulkan_mid_frame_submission_draws = 1312` (the value in the code). [PLAN]

### 4.4 Architecture diagram

```mermaid
flowchart TD
  subgraph L6["Layer 6: :app (Kotlin / Jetpack Compose)"]
    LIB["Game Library + SAF Picker"]
    DRV["Driver Manager"]
    POS["Posture UI (WindowManager)"]
    THM["Thermal Mode + bypass guidance"]
    CTL["Controller UI"]
    HUD["Telemetry HUD"]
  end
  subgraph RS["Rust workspace (emulator-core/src/main/rust)"]
    RT["xenia-android-runtime (FFI facade)"]
    ADPF["adpf_governor"]
    AUD["audio_pipeline"]
    SAF["saf_vfs"]
    XIR["xex_iso_reader"]
    TUR["turnip_loader"]
    PS["page_size"]
    EXB["exception_bridge"]
    WW["writewatch_tracker"]
    PCS["pipeline_cache_store"]
    IM["input_mapper"]
    TEL["telemetry_ring"]
  end
  subgraph CPP["C++"]
    BR["Thin bridges (< 200 LOC each)"]
    XC["Xenia Core: PPC, HIR, A64 JIT, Vulkan CP, HLE"]
  end
  subgraph SYS["Android / device"]
    SAFAPI["Storage Access Framework"]
    AAU["AAudio / Oboe"]
    PHM["PerformanceHintManager + Thermal API"]
    VK["Turnip Vulkan ICD (isolated namespace)"]
    INP["AInputEvent"]
  end
  LIB --> SAF
  LIB --> XIR
  DRV --> TUR
  POS --> RT
  THM --> ADPF
  CTL --> IM
  HUD --> TEL
  RT --> BR --> XC
  SAF --> SAFAPI
  XIR --> SAF
  AUD --> AAU
  ADPF --> PHM
  TUR --> VK
  IM --> INP
  XC --> PCS
  XC --> WW
  XC --> PS
  EXB --> WW
  XC --> AUD
  XC --> TEL
  TEL --> ADPF
  TEL --> HUD
```

---

## 5. Functional Requirements & User Stories

Notation: each epic has requirements (FR-), one or more user stories (US-), and Given/When/Then acceptance criteria (AC-). "Evidence" names the artifact QA must attach. Where a number is [PM], treat it as a tunable default.

### Epic LIB: SAF Game Library & Format Loading (crates `saf_vfs`, `xex_iso_reader`)

| ID | Requirement | Pri | Src |
|---|---|---|---|
| FR-LIB-1 | The user adds one or more game folders through the Android Storage Access Framework picker; permissions are persisted and survive reboot. | P0 | PLAN |
| FR-LIB-2 | The library scans selected trees for ISO, GOD and XEX content and lists each title. | P0 | PLAN |
| FR-LIB-3 | Files are opened as `pread`-capable file descriptors via `saf_vfs` with no JVM byte-array copy across JNI; `xex_iso_reader` provides zero-copy reads with a read-ahead prefetch ring. | P0 | PLAN |
| FR-LIB-4 | Each entry shows title name, Title ID, format, and cover art when available from the title's own metadata; a placeholder is shown otherwise. | P1 | PM |
| FR-LIB-5 | Storage access is SAF-scoped. The app does not request `MANAGE_EXTERNAL_STORAGE` unless a documented SAF limitation is proven in Phase 1 and the human approves it. | P0 | PM (supports PLAN's AppSec "SAF permission scoping") |
| FR-LIB-6 | Unreadable, truncated or unsupported files are listed as errors with a reason and never crash a scan. | P0 | PM |

**US-LIB-1.** As a Fold 7 Owner, I want to point the app at a folder of my games once so I never browse for them again.
- AC-LIB-1.1: *Given* no folders are configured, *when* I tap "Add folder" and select a tree, *then* the app stores a persistable URI permission and starts a scan within 1 s [PM].
- AC-LIB-1.2: *Given* a folder was added, *when* the device reboots and I open the app, *then* the library repopulates without re-prompting.
- AC-LIB-1.3: *Given* the app manifest, *when* AppSec inspects it, *then* `MANAGE_EXTERNAL_STORAGE` is absent (FR-LIB-5).

**US-LIB-2.** As a Fold 7 Owner, I want ISO, GOD and XEX files recognized automatically so I don't have to say what format they are.
- AC-LIB-2.1: *Given* a folder containing a valid ISO, a valid GOD package and a bare XEX, *when* the scan completes, *then* three entries appear with correct format labels and Title IDs.
- AC-LIB-2.2: *Given* a corrupted or truncated ISO, *when* the scan runs, *then* the entry shows "Unreadable: <reason>", other entries are unaffected, and the app does not crash (EC-10).
- AC-LIB-2.3: *Given* a 7 GB ISO on SAF storage, *when* a title is launched, *then* reads use a `pread` FD with no whole-file copy and no JVM-side buffering (verified by a test asserting no `byte[]` per-read path and by storage I/O counters).
- AC-LIB-2.4: *Given* a streaming title, *when* sequential reads occur, *then* the prefetch ring issues read-ahead and the telemetry shows read stalls (evidence: `telemetry_ring` dump).

**US-LIB-3.** As a Fold 7 Owner, I want to see what I own with names and covers so I can pick quickly.
- AC-LIB-3.1: *Given* a scanned title with embedded metadata, *when* the library renders, *then* its name and cover appear; *given* no metadata, *then* a placeholder and file name appear.

### Epic FOLD: Galaxy Z Fold 7 Postures & Display (Layer 6, `xenia-android-runtime`)

| ID | Requirement | Pri | Src |
|---|---|---|---|
| FR-FOLD-1 | Detect and react to three postures via Jetpack WindowManager: **Cover**, **Unfolded Flat**, **Half-opened Flex (Tabletop)**. | P0 | PLAN |
| FR-FOLD-2 | A **pre-rotation presenter blit** consumes the Vulkan surface transform (`VK_SURFACE_TRANSFORM_*` / `currentTransform`) so the compositor performs no extra rotation pass. | P0 | PLAN |
| FR-FOLD-3 | The swapchain is recreated on fold, unfold, rotation and size change without ending the emulation session. | P0 | PLAN |
| FR-FOLD-4 | The game viewport respects aspect ratio, display cutouts and safe areas per posture; it letterboxes the 4:3/16:9 game view rather than stretching. | P0 | PM |
| FR-FOLD-5 | In Flex mode, the game renders on the upper half and on-screen controls and HUD may occupy the lower half. User can disable the split. | P1 | PLAN (Flex/Tabletop) + PM |
| FR-FOLD-6 | Posture transitions complete with no more than 500 ms of visible interruption and with audio continuing [PM]. | P1 | PM |
| FR-FOLD-7 | UI meets WCAG AA contrast for all shell screens in every posture. | P1 | PLAN (UI/UX) |

**US-FOLD-1.** As a Fold 7 Owner, I want the game to fit the screen I'm using without stretching.
- AC-FOLD-1.1: *Given* a game running on the Unfolded Flat main display, *when* the viewport renders, *then* aspect ratio is preserved and no content is under a cutout or system gesture inset.
- AC-FOLD-1.2: *Given* a game running on the Cover screen, *when* I launch it, *then* the viewport fits the cover display with correct orientation and controls remain reachable.

**US-FOLD-2.** As a Fold 7 Owner, I want to half-fold the phone and get a tabletop layout.
- AC-FOLD-2.1: *Given* a running game in Flat, *when* the hinge moves to a half-open angle, *then* Flex mode engages, the game occupies the upper region and the controls/HUD region occupies the lower region.
- AC-FOLD-2.2: *Given* Flex split is disabled in settings, *when* the hinge is half-open, *then* the game stays full-screen and the setting persists.

**US-FOLD-3.** As the Implementation Agent, I need a pre-rotation presenter so the display path adds no compositor cost.
- AC-FOLD-3.1: *Given* the surface reports a non-identity transform, *when* the swapchain is created, *then* `preTransform` equals `currentTransform` and the blit applies the matching rotation (evidence: validation-layer run plus a GPU capture/trace showing no compositor rotation).
- AC-FOLD-3.2: *Given* a rotation or fold event mid-run, *when* the transform changes, *then* the swapchain is recreated with the new transform in one frame boundary, with no crash and no stale-orientation frame persisting beyond 2 presented frames [PM].

### Epic DRV: In-App Driver Manager (crate `turnip_loader`)

| ID | Requirement | Pri | Src |
|---|---|---|---|
| FR-DRV-1 | Import a Mesa Turnip A8xx driver package (`.zip`, and `.so` if the Architect approves a bare-library path) from SAF. | P0 | PLAN / brief |
| FR-DRV-2 | Compute SHA-256 of every package and show status: Verified (matches a known-good manifest entry), Unverified (user-imported, hash not in manifest), or Mismatch (blocked). | P0 | PLAN |
| FR-DRV-3 | Extract to a private app directory with path-traversal protection and ABI/content validation (presence of `libvulkan_freedreno.so`, arm64 ELF). | P0 | PLAN (AppSec) + PM |
| FR-DRV-4 | Load via `adrenotools_open_libvulkan` in an isolated linker namespace, rootless, before any Vulkan call. No direct `libvulkan.so` link. Not met by the code: libadrenotools is not in the tree, so the bundled driver cannot be used and the device's own Vulkan driver stays in use (ADR-0011). | P0 | PLAN |
| FR-DRV-5 | Maintain a driver list: select active, delete, view hash, and keep the previous known-good as an automatic fallback. | P0 | PM |
| FR-DRV-6 | If a driver fails to initialize (loader error, `vkCreateInstance` failure, crash during init), the app rolls back to the last known-good driver and reports the reason. | P0 | PM |
| FR-DRV-7 | A pinned known-good Turnip A8xx build is identified by Mesa MR set `39874, 44838, 46551` (Architect locks exact commits in Phase 1). Distribution mode is OQ-3. | P0 | PLAN |

**US-DRV-1.** As a Driver Power User, I want to import a Turnip ZIP and see whether it's verified.
- AC-DRV-1.1: *Given* a ZIP whose SHA-256 is in the known-good manifest, *when* I import it, *then* the status shows Verified with the hash, and it becomes selectable.
- AC-DRV-1.2: *Given* a ZIP whose hash is not in the manifest but is otherwise structurally valid, *when* I import it, *then* the status shows Unverified with a warning, and selecting it requires explicit confirmation.
- AC-DRV-1.3: *Given* a ZIP with `../` or absolute path entries, *when* I import it, *then* extraction is refused and nothing is written outside the private driver directory (evidence: AppSec path-traversal test).

**US-DRV-2.** As a Fold 7 Owner, I want a bad driver to never brick the app.
- AC-DRV-2.1: *Given* an active driver that crashes or fails Vulkan instance creation on launch, *when* the app restarts, *then* it auto-selects the previous known-good driver, shows a non-blocking explanation, and the library remains usable (EC-4).
- AC-DRV-2.2: *Given* the build artifacts, *when* the zero-linkage audit runs, *then* no emulator binary lists `libvulkan.so` as `DT_NEEDED` (GATE-C6).

### Epic THM: Thermal Mode & ADPF Governor (crate `adpf_governor`, UI in Layer 6)

The Plan defines a **Thermal Mode toggle**, a **closed-loop ADPF + Thermal API governor** with `AThermal_getThermalHeadroom` polled at 1 Hz, and a **two-tier thermal ladder** designed to prevent the cliff at 38–43 °C. It does not define tier thresholds or the toggle's semantics, so those are [PM] defaults below.

| ID | Requirement | Pri | Src |
|---|---|---|---|
| FR-THM-1 | A Thermal Mode toggle is available in-library and in-game. **Off** = Standard: the title keeps its own rate and Android's thermal limits protect the device (ADR-0018). **On** = Thermal Mode: ladder engages earlier and the target is capped conservatively for long sessions. A three-state selector is OQ-5. | P0 | PLAN (toggle) + PM (semantics) |
| FR-THM-2 | The governor feeds ADPF `PerformanceHintManager` sessions with target and actual work durations and polls `AThermal_getThermalHeadroom` at 1 Hz. | P0 | PLAN |
| FR-THM-3 | **Two-tier ladder.** Tier 1 (soft): reduce hinted load and shed optional work (e.g., HUD sampling rate, background flush priority). Tier 2 (hard): step the frame-rate limiter down in discrete steps (e.g., 30 to 24 to 20 FPS with even frame pacing) and cap worker threads. Which knobs each tier uses is an Architect ADR; the frame-rate steps apply in Thermal Mode only (ADR-0018). | P0 | PLAN (two-tier) + PM (actions) |
| FR-THM-4 | **Hysteresis.** Entering a tier uses a higher headroom threshold than leaving it, plus a minimum dwell time, to prevent oscillation. Starting defaults [PM]: enter T1 at headroom ≥ 0.80, exit < 0.70; enter T2 at ≥ 0.95, exit < 0.85; minimum dwell 30 s; recovery steps one tier at a time. Calibrate against 38–43 °C skin temperature on a physical device (OQ-2). ADR-0015 sets the calibrated values. | P0 | PM |
| FR-THM-5 | The state machine is zero-allocation and lock-free on the hot path; it never blocks the render thread. | P0 | PLAN |
| FR-THM-6 | The app shows current thermal state (Cool / Warm / Throttled) in the HUD and a notification-free in-app banner when a tier engages. | P1 | PM |
| FR-THM-7 | **Bypass-charging guidance.** When the device is charging during a session, the app shows one-time (dismissible, re-enable in settings) guidance on Samsung's "Pause USB Power Delivery" / bypass-charging option to reduce heat, and links to a guide shipped by the Technical Writer. The app does not claim it can toggle the setting unless Phase 1 proves an API exists. | P1 | PLAN (guidance) + PM |
| FR-THM-8 | Detection of charging state uses the standard Android battery APIs; absence of Samsung-specific features degrades to generic "reduce charging heat" text, never an error. | P1 | PM |

**US-THM-1.** As a Fold 7 Owner, I want long sessions not to collapse into a slideshow.
- AC-THM-1.1: *Given* a cool device and a priority title in gameplay, *when* 30 minutes elapse, *then* frame pacing holds 30 FPS (NFR-1) with the governor in Tier 0.
- AC-THM-1.2: *Given* thermal headroom crosses the Tier 1 entry threshold, *when* the governor evaluates, *then* Tier 1 engages within 2 s (two polls), the HUD shows it, and no frame-time p99 regression above 2× baseline occurs during the transition [PM].
- AC-THM-1.3: *Given* Tier 2 is active, *when* headroom drops below the Tier 2 exit threshold for the minimum dwell time, *then* the governor steps back exactly one tier and does not oscillate more than once per 60 s under a steady load (evidence: `telemetry_ring` dump over a 20-minute soak).
- AC-THM-1.4: *Given* any thermal state, *when* running, *then* the app never terminates due to a thermal condition it could have mitigated, and the Tier 2 floor remains playable (≥ 20 FPS paced) [PM].

**US-THM-2.** As a Fold 7 Owner, I want a simple switch that makes the device run cooler.
- AC-THM-2.1: *Given* Thermal Mode is on, *when* a session runs for 30 minutes under identical load, *then* the time-to-first-Tier-2 is longer than with it off, or the average skin temperature proxy (headroom) is lower (evidence: A/B soak telemetry).
- AC-THM-2.2: *Given* I toggle Thermal Mode mid-game, *when* confirmed, *then* the change applies within 2 s without restarting the game.

**US-THM-3.** As a Fold 7 Owner, I want to be told how to avoid charging heat.
- AC-THM-3.1: *Given* a plugged-in device in a session, *when* the session starts (first time), *then* a dismissible card explains Pause USB Power Delivery / bypass charging and offers "Don't show again".
- AC-THM-3.2: *Given* an unplugged device, *when* a session starts, *then* no charging guidance appears.

### Epic AUD: Audio Pipeline (crate `audio_pipeline`)

| ID | Requirement | Pri | Src |
|---|---|---|---|
| FR-AUD-1 | Audio output uses Exclusive LowLatency AAudio/Oboe from native code only; the APK contains no `AudioTrack` usage. | P0 | PLAN |
| FR-AUD-2 | A 16000/3 µs XMA2 pump feeds a lock-free SPSC ring; the real-time callback performs no heap allocation, locks or blocking calls. | P0 | PLAN |
| FR-AUD-3 | On underrun, output applies a short fade rather than a hard click or silence-gap pop. | P0 | PLAN |
| FR-AUD-4 | Route changes (Bluetooth connect/disconnect, wired headset) automatically rebuild the AAudio stream and resume playback in sync with emulation time. | P0 | PLAN |
| FR-AUD-5 | Exclusive mode falls back to shared LowLatency if exclusive is refused (e.g., Bluetooth A2DP), with the active mode shown in the HUD. | P1 | PM |
| FR-AUD-6 | Sample-rate conversion handles the device/route rate without altering emulation timing. | P1 | PM |

**US-AUD-1.** As a Fold 7 Owner, I want crisp low-latency sound with no crackle.
- AC-AUD-1.1: *Given* a running title on the speakers, *when* played for 10 minutes at nominal load, *then* underruns are ≤ 1 per 10 minutes [PM] and no audible clicks occur (evidence: `telemetry_ring` underrun counter).
- AC-AUD-1.2: *Given* the APK, *when* the static audit greps decompiled classes and manifest, *then* no reference to `android.media.AudioTrack` exists (GATE-C9).
- AC-AUD-1.3: *Given* the audio callback, *when* reviewed and run under a debug allocator/guard, *then* zero allocations and zero lock acquisitions occur in the callback path.

**US-AUD-2.** As a Fold 7 Owner, I want Bluetooth headphones to reconnect without freezing the game.
- AC-AUD-2.1: *Given* audio on speakers, *when* Bluetooth headphones connect, *then* the stream rebuilds on the new route within 2 s [PM] with no render-thread stall > 1 frame time.
- AC-AUD-2.2: *Given* audio on Bluetooth, *when* the headphones disconnect, *then* audio moves to the speaker (or pauses per setting) without a hang and without a game crash (EC-5).
- AC-AUD-2.3: *Given* repeated connect/disconnect 20 times in a row, *when* observed, *then* no leaked streams, no deadlock, and A/V stays in sync.

### Epic INP: Controller & Input Mapping (crate `input_mapper`)

| ID | Requirement | Pri | Src |
|---|---|---|---|
| FR-INP-1 | Gamepads over USB-C and Bluetooth are read natively via `AInputEvent` off the JVM/UI thread. | P0 | PLAN |
| FR-INP-2 | `input_mapper` merges `AXIS_LTRIGGER/RTRIGGER` with `AXIS_BRAKE/GAS` so controllers that report triggers on either axis pair work, preserving full analog range (critical for Forza). | P0 | PLAN |
| FR-INP-3 | Per-stick and per-trigger deadzone curves are configurable, with sane defaults and a reset. | P1 | PLAN |
| FR-INP-4 | Haptics/rumble is forwarded where the controller or device supports it; otherwise silently skipped. | P1 | PLAN |
| FR-INP-5 | Controller button remapping and a controller UI in `:app`. | P1 | PLAN (controller UI) |
| FR-INP-6 | Touch-overlay fallback for when no controller is connected, which can live in the Flex lower region. Not implemented: a physical gamepad is required. | P2 | PM |
| FR-INP-7 | A controller disconnect pauses the game (configurable) and shows a reconnect prompt; reconnect resumes with mapping intact. | P0 | PM |
| FR-INP-8 | The input path from event to emulated pad state is sub-millisecond inside native code (excluding OS/BT latency). | P1 | PLAN |

**US-INP-1.** As a racing fan, I want analog throttle and brake.
- AC-INP-1.1: *Given* a controller reporting `AXIS_GAS` / `AXIS_BRAKE` but not `AXIS_*TRIGGER`, *when* I press the right trigger half-way, *then* the emulated trigger reads ≈ 50% (±5%) in Forza.
- AC-INP-1.2: *Given* a controller reporting `AXIS_RTRIGGER` only, *when* I press fully, *then* the emulated trigger reads 100% and rests at 0% with no drift.
- AC-INP-1.3: *Given* both axis pairs report simultaneously, *when* input arrives, *then* the merger takes the greater magnitude and produces no jitter or double-counting.

**US-INP-2.** As a Fold 7 Owner, I want sticks without drift.
- AC-INP-2.1: *Given* default deadzones, *when* a stick rests, *then* output is exactly zero; *given* custom curves, *then* output follows the configured curve within test tolerance (host unit test with golden values).

**US-INP-3.** As a Fold 7 Owner, I want a controller dropout mid-race not to ruin it.
- AC-INP-3.1: *Given* a game running with pause-on-disconnect enabled, *when* the controller disconnects, *then* the game pauses within 1 frame, a reconnect prompt appears, and on reconnect I resume with prior mapping (EC-12).
- AC-INP-3.2: *Given* pause-on-disconnect is disabled, *when* the controller disconnects, *then* inputs neutralize (no stuck throttle) and a non-blocking toast appears.

### Epic CFG: Per-Game Configuration Overrides

| ID | Requirement | Pri | Src |
|---|---|---|---|
| FR-CFG-1 | Configuration is layered: shipped base `xenia-canary.config.toml`, then shipped per-game profile keyed by **Title ID**, then user overrides. | P0 | PLAN |
| FR-CFG-2 | Shipped profiles exist for: Ninja Gaiden 2 (`544307D5`), Fable II (`4D5307F1`), Forza, Gears of War / Crysis / Halo Reach. Title IDs for Forza, Gears, Crysis and Halo Reach are **not** in the Plan and must be supplied by Data & AI Engineer from the user's own copies or public references (RK-6). | P1 | PLAN (titles) |
| FR-CFG-3 | Users can view effective values, edit overrides, and **Reset to default** per game and per key. | P0 | PM |
| FR-CFG-4 | Invalid or unknown keys are rejected with an error message; the base config is never corrupted. | P0 | PM |
| FR-CFG-5 | Profiles can be tagged with the driver and Thermal Mode they were tuned with. | P2 | PM |
| FR-CFG-6 | Profile contents (values tuned per game) are a Phase 2 / M6 deliverable measured with telemetry; this PRD fixes the mechanism, not the numbers. | P1 | PLAN (M6) |

**US-CFG-1.** As a Fold 7 Owner, I want priority games to start with tuned settings.
- AC-CFG-1.1: *Given* Ninja Gaiden 2 (Title ID `544307D5`), *when* I launch it for the first time, *then* its shipped profile is applied and the HUD/settings show "Profile: Ninja Gaiden 2 (default)".
- AC-CFG-1.2: *Given* a title with no shipped profile, *when* I launch it, *then* the base config applies and the UI offers "Create profile".

**US-CFG-2.** As a Power User, I want to override one setting and be able to undo it.
- AC-CFG-2.1: *Given* an override of one key, *when* I tap Reset to default, *then* that key reverts to the shipped profile value and the file contains no stale override.
- AC-CFG-2.2: *Given* a per-game profile and a user override, *when* the effective config is computed, *then* precedence is user > per-game > base and a unit test proves it.

### Epic PLC: Pipeline Cache Management (crate `pipeline_cache_store`)

| ID | Requirement | Pri | Src |
|---|---|---|---|
| FR-PLC-1 | A persistent LRU store of up to **4 GiB** holds `VkPipelineCache` data and SPIR-V blobs (`mmap`, `xxh3` keys, `zstd`, atomic rename). | P0 | PLAN |
| FR-PLC-2 | A background flush thread writes the cache; the render thread never blocks on disk. | P0 | PLAN |
| FR-PLC-3 | Cache entries are keyed by driver identity (Turnip build hash plus `pipelineCacheUUID`/vendor/device) so a driver update or switch invalidates incompatible data rather than reusing it. | P0 | PM (required for correctness) |
| FR-PLC-4 | A storage budget is enforced: the effective cap is `min(4 GiB, free-space-based limit)` with a floor; eviction is least-recently-used. Default free-space policy [PM]: leave at least 2 GiB free on the volume. | P0 | PM |
| FR-PLC-5 | Writes are crash-safe: a partial write or kill during flush never produces a corrupted, loadable cache (atomic rename plus checksum on read). | P0 | PLAN |
| FR-PLC-6 | Settings show cache size, per-title breakdown, hit rate, and offer Clear all / Clear per title. | P1 | PM |

**US-PLC-1.** As a Fold 7 Owner, I want shader stutter to disappear after the first play.
- AC-PLC-1.1: *Given* a title played once, *when* I replay the same scene, *then* shader compile stalls (HUD counter) drop by at least 80% [PM] versus the first run and the hit rate is displayed.
- AC-PLC-1.2: *Given* the flush thread is writing, *when* the render thread runs, *then* no render frame is delayed by cache I/O > 1 ms in the trace [PM].

**US-PLC-2.** As a Driver Power User, I want a driver update to never reuse a bad cache.
- AC-PLC-2.1: *Given* a cache built under driver A, *when* I activate driver B, *then* A's entries are not fed to B; they are kept (if budget allows) under A's key or purged per policy and B starts a fresh namespace.
- AC-PLC-2.2: *Given* a corrupted cache file (checksum fail), *when* the app starts, *then* only the affected blob is dropped, a log line is written, and no crash occurs.

**US-PLC-3.** As a Fold 7 Owner with a full phone, I want the app to cope.
- AC-PLC-3.1: *Given* free space below the floor, *when* the cache would grow, *then* it evicts LRU entries to fit a reduced cap, shows a non-fatal warning once, and the game keeps running (EC-7).

### Epic TEL: Telemetry HUD & Diagnostics (crate `telemetry_ring`)

| ID | Requirement | Pri | Src |
|---|---|---|---|
| FR-TEL-1 | `telemetry_ring` records, lock-free and allocation-free on the writer side: frame time, CPU/GPU work duration, thermal headroom, GMEM/FBO counters, JIT cache usage. | P0 | PLAN |
| FR-TEL-2 | Consumers: the ADPF governor, the Compose HUD, and benchmark CSV/JSON dumps. | P0 | PLAN |
| FR-TEL-3 | An optional HUD shows: FPS, frame time p95/p99, thermal state and headroom, ADPF target vs actual, shader-compile stutter count, pipeline-cache hit rate, audio underruns, active audio mode, driver name/hash status, and memory/page-size mode (reports the runtime page size, e.g., 16384). | P1 | PLAN (HUD) + PM (fields) |
| FR-TEL-4 | The HUD is toggleable in-game and by default off; it never changes frame pacing by more than 2% when on [PM]. | P1 | PM |
| FR-TEL-5 | **Export diagnostic bundle** (zip: logs, config in effect, driver hash, device/OS/kernel page size, telemetry CSV/JSON, tombstone excerpt if any) through a user-initiated share. No automatic upload. | P1 | PM |
| FR-TEL-6 | Telemetry schema is versioned and defined in Phase 1 as an FFI contract. | P0 | PLAN |

**US-TEL-1.** As a Power User, I want to see why a game stutters.
- AC-TEL-1.1: *Given* the HUD is on, *when* a shader compile occurs, *then* the stutter counter increments and the frame-time p99 reflects the spike.
- AC-TEL-1.2: *Given* the HUD is toggled, *when* I toggle it 50 times during play, *then* no crash or frame pacing change > 2% occurs.

**US-TEL-2.** As the QA Agent, I need a machine-readable benchmark dump.
- AC-TEL-2.1: *Given* a 60-second trace session, *when* I request export, *then* a CSV and JSON with the schema version are produced and parse without error; the values match HUD readings within 1%.
- AC-TEL-2.2: *Given* the export bundle, *when* AppSec inspects it, *then* it contains no host filesystem paths beyond app-private ones, and no content from game files.

### Epic GATES: Claude Fable Build, Neatness & Optimization Gates

These are product requirements on the delivery process; the CI details are in section 8.

| ID | Requirement | Pri | Src |
|---|---|---|---|
| FR-GATE-1 | Local/CI script runs all checks on every Claude Fable deliverable before handoff. | P0 | PLAN |
| FR-GATE-2 | Release builds use fat LTO and PGO from representative traces; Cross-language ThinLTO is attempted with fallback. | P0 | PLAN |
| FR-GATE-3 | One reproducible container produces the same inputs, tool versions and a deterministic signed APK. | P0 | PLAN |

**US-GATE-1.** As the Code Reviewer, I want mechanical gates to reject messy PRs automatically.
- AC-GATE-1.1: *Given* a PR with a C++ bridge of 200 or more lines, *when* the LOC gate runs, *then* it fails with the file name and count.
- AC-GATE-1.2: *Given* a PR with a clippy warning, *when* `cargo clippy -- -D warnings` runs, *then* the build fails.
- AC-GATE-1.3: *Given* a PR with an `unsafe` block lacking a `// SAFETY:` comment, *when* the lint/script runs, *then* it fails.
- AC-GATE-1.4: *Given* any produced `.so`, *when* `readelf -l` runs, *then* every `LOAD` segment has alignment ≥ `0x4000`.
- AC-GATE-1.5: *Given* the built artifacts, *when* `llvm-objdump` disassembles all arm64 code, *then* zero SVE/SVE2 instructions appear.
- AC-GATE-1.6: *Given* a clean checkout, *when* the documented single command runs in the build container twice, *then* the two signed APKs are byte-identical apart from the signature, or the delta is documented and approved (OQ-8).

---

## 6. Edge Cases & Failure Modes

| ID | Scenario | Required behaviour | Evidence | Pri |
|---|---|---|---|---|
| EC-1 | **Thermal cliff at 38–43 °C skin temperature.** Sustained load pushes the device through the range where the OS throttles abruptly. | Governor reacts to headroom trends before the OS cliff, climbs tiers per FR-THM-3, uses hysteresis and dwell time (FR-THM-4) to avoid oscillation, steps down one tier at a time on recovery, and never produces a hard shutdown or a sudden slideshow; frame pacing stays even at reduced caps. | 20+ minute soak on a Fold 7 (or logged simulated-headroom injection in CI) showing tier transitions with ≤ 1 oscillation per 60 s. | P0 |
| EC-2 | **16 KB page faults at the guest base `0xE0000000`** (and any mapping) on 16 KB kernels. | All mapping, protection, guard-page and writewatch granularity derive from `sysconf(_SC_PAGESIZE)` through `page_size`. `writewatch_tracker` tracks dirty state at the runtime page size and coalesces ranges. `exception_bridge` handles `SIGSEGV` async-signal-safely, forwards MMIO/writewatch faults into C++, and passes unrelated faults on (no swallowing real crashes). A 4 KB assumption anywhere is a defect. | 16 KB-kernel boot test (M2 exit), host tests parameterized for 4/16/64 KB, tests of the fault path under a synthetic fault storm, grep gate for hardcoded `4096`/`0x1000` outside the documented emitter offset. | P0 |
| EC-3 | **SELinux W^X JIT denials.** The kernel/SELinux policy denies writable+executable mappings or `execmem`/anonymous exec. | The JIT uses dual-mapped RW/RX `memfd` regions (never a single RWX mapping) with `__builtin___clear_cache` after writes. If a mapping call is denied, the app aborts that launch cleanly with a specific user-visible error ("JIT memory could not be mapped: <errno>"), logs the denial reason, and never loops or crashes silently. | M2 exit test: emits and executes test blocks with no AVC denial in `logcat`/dmesg; negative test simulates `EACCES` and checks the error path. | P0 |
| EC-4 | **Corrupted, mismatched or incompatible Turnip ZIP.** SHA-256 mismatch, missing `libvulkan_freedreno.so`, wrong ABI, truncated archive, or a driver that crashes during init. | SHA-256 mismatch: blocked, not loaded. Missing library or wrong ABI/ELF class: rejected at import with a precise message. Truncated/invalid ZIP: rejected, partial extraction removed. Crash-on-init: detected on next start, driver marked bad and rolled back (FR-DRV-6). No state where the app cannot start without clearing data. | Fixture ZIPs for each failure class (synthetic, no copyrighted content); crash-loop test. | P0 |
| EC-5 | **Bluetooth audio disconnects/reconnects mid-frame.** | The audio callback never blocks the render thread; the AAudio stream is rebuilt automatically; emulation continues; underrun fade covers the gap; audio resyncs to emulation time on resume. | 20× connect/disconnect automation with render frame-time p99 unaffected. | P0 |
| EC-6 | **Fold/unfold/Flex hinge transition mid-gameplay.** | Surface is lost/recreated; swapchain and pre-rotation transform are updated; emulation state, save state and audio persist; no crash, no leaked Vulkan objects. | Posture-switch soak (Flat to Flex to Cover to Flat, ≥ 50 transitions) with validation layers clean and no growth in Vulkan object counts. | P0 |
| EC-7 | **Low storage for the 4 GiB pipeline cache.** | Cap is reduced to fit the budget (FR-PLC-4), LRU evicts, a single non-fatal warning is shown, the game continues, and the user can clear cache. | Test with a mocked low-free-space provider and a real near-full volume. | P0 |
| EC-8 | **SAF permission revoked** (user removes access, folder deleted, SD/USB volume ejected). | Affected entries show "Access lost: re-grant"; a running game from that tree gets I/O errors surfaced as a pause-and-dialog, not a native crash; the library stays usable. | Revoke-while-running test. | P0 |
| EC-9 | **Low memory / process death.** Android kills the background app. | On return, the app restarts cleanly to the library; the pipeline cache and config are intact (atomic writes). Optionally restore last-launched title (P2). | Background-kill test. | P1 |
| EC-10 | **Corrupted ISO/GOD/XEX.** Bad header, truncated file, read errors mid-stream. | Scan marks unreadable; launch-time read errors are returned as `pread` errors to HLE as I/O failures, not UB; the app shows an error and returns to the library. | Fuzz-style tests on the parsers (host). | P0 |
| EC-11 | **Panic or FFI misuse.** | Rust crates are panic-free at the FFI edge (error codes); `panic="abort"` in release means a panic is a crash, so the edge uses `catch_unwind` or no-panic design for debug and a fatal-error log in release, symbolicated from split DWARF. | clippy with panic lints at FFI crates; fault-injection tests. | P0 |
| EC-12 | **Controller disconnects mid-race** (or both axis pairs report, or none). | See FR-INP-7 / AC-INP-3.x. Stuck inputs are impossible: disconnect zeroes all axes. | Hot-unplug test with Forza-style full throttle. | P0 |
| EC-13 | **Thermal API unavailable or stale** (OEM returns NaN/negative headroom, or API missing). | Governor falls back to a conservative time-based and frame-time-based policy; logs once; HUD shows "thermal: n/a". | Unit tests with injected NaN/negative values. | P1 |
| EC-14 | **Driver and cache mismatch after OS update** (Vulkan device UUID changes). | Cache namespace re-keys (FR-PLC-3); first launch is slower with a one-time notice. | Simulated UUID change test. | P1 |
| EC-15 | **Driver imported while a game is running.** | Import allowed; activation deferred until the next game launch, with a message. | UI test. | P1 |
| EC-16 | **Rotation or display-size change at Cover/Flat boundary during a pause.** | Viewport recomputed on resume; no letterbox corruption. | Posture test. | P1 |
| EC-17 | **Disk-full on diagnostics export or config write.** | Export fails with a clear message; config writes are atomic (temp+rename) so existing config is never truncated. | Mocked ENOSPC test. | P1 |

---

## 7. Non-Functional Requirements

| ID | Category | Requirement | Verification | Pri | Src |
|---|---|---|---|---|---|
| NFR-1 | Performance | **30 FPS sustained while cool** in the priority titles (list in FR-CFG-2) after warm-up, measured as median ≥ 30 and frame-time p99 within an agreed bound over a 30-minute run. Exact p99 bound and "cool" definition (headroom < Tier 1 entry) are set at Gate 2. | On-device benchmark with `telemetry_ring` output. | P0 | PLAN (M5 exit) |
| NFR-2 | Performance | **Graceful thermal degradation.** When warm, frame rate steps down in discrete tiers with even pacing; no thermal shutdown, no sudden slideshow, and recovery is stepwise. | EC-1 soak. | P0 | PLAN |
| NFR-3 | Performance | Hot paths (frame present, dirty-range coalescing, audio callback, input) make no per-draw or per-instruction FFI crossings, no heap allocation and no locks. | Code review, allocator guard tests. | P0 | PLAN |
| NFR-4 | Performance | UI stays responsive: shell screens render at the display refresh rate without jank spikes > 32 ms while a game is not running [PM]. | Macrobenchmark. | P2 | PM |
| NFR-5 | Memory safety | **Zero UB in Rust crates**: `cargo miri test` passes on pure-Rust lock-free structures (SPSC ring, `telemetry_ring`, `writewatch_tracker` bitmap, LRU index); crates that call OS APIs are covered by unit tests with the OS layer abstracted. `#![deny(unsafe_op_in_unsafe_fn)]` everywhere. | CI. | P0 | PLAN |
| NFR-6 | Memory safety | Every `unsafe` block has a `// SAFETY:` comment and, where feasible, a unit test; total `unsafe` surface in `exception_bridge` is minimal and separately reviewed. | Review plus lint script. | P0 | PLAN |
| NFR-7 | Compatibility | **16 KB page-size agnostic everywhere**: no hardcoded 4 KB; ELF `LOAD` alignment ≥ `0x4000`; runtime page-size queried. | GATE-C4, EC-2. | P0 | PLAN |
| NFR-8 | Compatibility | **arm64-v8a only; zero SVE/SVE2** in all shipped code. | GATE-C5. | P0 | PLAN |
| NFR-9 | Compatibility | Targets the Fold 7's Android version; `minSdk` and `targetSdk` are pinned by the Architect (the ADPF and Thermal NDK APIs must be available, with graceful fallback per EC-13). | Phase 1 toolchain matrix. | P0 | PM |
| NFR-10 | Build | **Reproducible Gradle + CMake + Cargo build** from a pinned container (NDK r29, Rust toolchain via `rust-toolchain.toml`, `cargo-ndk`, pinned Turnip commits). | GATE-C1, GATE-C10. | P0 | PLAN |
| NFR-11 | Release | **Deterministic signed APK** with split-symbol archival for crash symbolication. | DevOps pipeline. | P0 | PLAN |
| NFR-12 | Release | Clean CI: all checks in section 8 green on the release candidate, with logs attached to the Gate 3 package. | Gate 3 review. | P0 | PLAN |
| NFR-13 | Legal | **No bundled copyrighted assets** (NG-2). A repo scan and an APK content audit show only original or permissively licensed assets, with third-party licenses (Xenia, Mesa Turnip, `libadrenotools`, Oboe, crates) listed in an in-app notices screen. | AppSec / Compliance. | P0 | brief + PM |
| NFR-14 | Privacy | **Local-only operation.** No analytics, crash upload or network calls in the shipped app (no `INTERNET` permission unless Phase 1 justifies one and the human approves). Diagnostics are exported only by explicit user action. | Manifest and network audit. | P0 | PM |
| NFR-15 | Security | Driver extraction is path-traversal safe; ZIP bombs are bounded (max extracted size, entry count); SAF access is least-privilege; no secrets, keystores or host paths in the repo (`gitleaks`); dependency CVE scan (`cargo-audit`). | AppSec sign-off. | P0 | PLAN |
| NFR-16 | Accessibility | Shell UI meets WCAG AA; text scales; controls have content descriptions; shell is operable with a controller. | UI tests. | P1 | PLAN (WCAG AA) + PM |
| NFR-17 | Upstream hygiene | Diffs against upstream Xenia are minimal and clean so rebasing stays feasible; no host-path assumptions. | Code Reviewer. | P1 | PLAN |
| NFR-18 | Observability | Crash tombstones symbolicate with archived split DWARF; thermal/FPS regression baselines exist for soak monitoring. | SRE runbooks. | P1 | PLAN |

---

## 8. Engineering Gates

### 8.1 Human approval gates [PLAN]

| ID | Gate | Phase | Evidence presented | Effect |
|---|---|---|---|---|
| GATE-H1 | Gate 1 | Phase 0 | This PRD plus open decisions (section 11) | No architecture or coding until approved |
| GATE-H2 | Gate 2 | Phase 1 | Architecture package: ADRs, FFI contract headers, `telemetry_ring` schema, repo layout, pinned toolchain matrix, `AGENTS.md` | No Claude Fable code generation until approved |
| GATE-H3 | Gate 3 | Phase 3 | Test proof, benchmark telemetry, review comments, security findings, PRs | Approval or requested fixes |
| GATE-H4 | Gate 4 | Phase 4 | Final signed APK, compatibility/efficacy benchmarks, release package | Go-ahead to release |

### 8.2 Automated build, neatness and optimization gates (every commit)

| ID | Check | Pass criterion | Tool | Src |
|---|---|---|---|---|
| GATE-C1 | Clean build | `./gradlew assembleDebug` (and release) succeeds from a clean checkout; Gradle + CMake + Cargo | Gradle, CMake, `cargo-ndk` | PLAN |
| GATE-C2 | Lint | `cargo clippy -- -D warnings` yields zero warnings | clippy | PLAN |
| GATE-C3 | UB check | `cargo miri test` passes on pure-Rust lock-free structures | miri | PLAN |
| GATE-C4 | 16 KB ELF alignment | `readelf -l` shows every `LOAD` segment aligned to `0x4000` in all shipped `.so` | binutils | PLAN |
| GATE-C5 | Zero SVE/SVE2 | `llvm-objdump` of all arm64 code finds zero SVE/SVE2 instructions | LLVM | PLAN |
| GATE-C6 | No direct Vulkan linkage | No shipped binary has `libvulkan.so` in `DT_NEEDED`; `VK_NO_PROTOTYPES=1` | readelf | PLAN |
| GATE-C7 | Bridge LOC cap | Every C++ Android bridge < 200 LOC | script | PLAN |
| GATE-C8 | Unsafe hygiene | `#![deny(unsafe_op_in_unsafe_fn)]` set; each `unsafe` has `// SAFETY:` | clippy plus script | PLAN |
| GATE-C9 | No Java AudioTrack | No `AudioTrack` in the APK classes | script | PLAN/brief |
| GATE-C10 | Reproducible/deterministic release | Pinned container; deterministic signed APK; split symbols archived | DevOps pipeline | PLAN |
| GATE-C11 | Security hygiene | `cargo-audit` and `gitleaks` clean | AppSec | PLAN |
| GATE-C12 | Release optimization | Fat LTO, PGO from the five reference traces, Cross-LTO attempted with C ABI fallback | build config | PLAN |

Independent verification (Phase 3, sequential, Claude Fable only fixes findings): **QA Evaluator** (unit, miri, ELF and SVE audits, zero `libvulkan.so` linkage, Fold 7 soak: 30 FPS cool, thermal cliff, BT reconnect, posture switches, with attached proof), **Code Reviewer** (neatness, LOC cap, `unsafe` comments, lock-free correctness, upstream diff minimality), **AppSec Engineer** (Turnip ZIP verification and traversal, SELinux W^X, SAF scoping, signing hygiene, CVEs). [PLAN]

---

## 9. Milestones / Phased Delivery

Phases and milestones are as defined in the Plan; this table adds the PRD requirements each exit proves.

| Phase / Milestone | Scope [PLAN] | Exit criterion [PLAN] | PRD IDs proven |
|---|---|---|---|
| Phase 0: Intake | PM plus Codebase Navigator upstream viability check; this PRD | GATE-H1 | OQ-1 to OQ-15 answered |
| Phase 1: Architecture & toolchain lock | ADRs (upstream base, `cxx` vs C ABI, 16 KB memory map, dual-mapped W^X JIT, Turnip pin, crates, Cross-LTO/PGO), FFI headers, `telemetry_ring` schema, repo layout, `AGENTS.md`, pinned toolchain | GATE-H2 | NFR-9, NFR-10, FR-TEL-6 |
| M0: Foundation & reproducible build | Two-module Gradle, NDK r29/CMake, Cargo workspace, Xenia submodule, `hello_from_rust()`, `useLegacyPackaging = true`, `VK_NO_PROTOTYPES=1`, 16 KB flags, local CI script | Clean `assembleDebug` plus green binary audits | GATE-C1, C4–C7, G-11 |
| M1: Rust runtime & hot-path crates | `page_size`, `adpf_governor`, `audio_pipeline`, `saf_vfs`, `xex_iso_reader`, `input_mapper`, `telemetry_ring`, `writewatch_tracker`, `pipeline_cache_store` with unit + Miri tests | Debug APK boots, logs live thermal headroom, passes Miri and unit suites | FR-THM-2/5, FR-AUD-2, FR-TEL-1, GATE-C2, C3, C8 |
| M2: Memory arena & dual-mapped W^X JIT | 512 MiB `memfd`, `0xE0000000` mapping, dual-mapped RW/RX cache, `exception_bridge`, `AHardwareBuffer` path with `writewatch_tracker` fallback | 16 KB kernel boots cleanly; JIT emits and executes test blocks with no SELinux violations | EC-2, EC-3, NFR-7 |
| M3: Turnip A8xx loader & Vulkan 1.4 bring-up | `turnip_loader`, Vulkan FBO path, 1× scale, mid-frame submission setting, `pipeline_cache_store` integration | Verified Turnip load and a rendered frame on Fold 7 / Vulkan harness | FR-DRV-2/3/4/7, FR-PLC-1/2, EC-4 |
| M4: A64 backend & first bootable title | `XE_ARCH_ARM64`, `A64Backend`, HIR context promotion and DSE, inline `MRS CNTVCT_EL0` ×125/48, first retail XEX boot | Representative XEX / Ninja Gaiden 2 boots to gameplay | G-2 |
| M5: Fold 7 Compose shell & polish | Compose library, SAF picker, Driver Manager, postures, pre-rotation blit, Thermal Mode, bypass guidance, controller UI, HUD | 30 FPS sustained while cool; graceful ADPF ladder; clean posture transitions | FR-LIB, FR-FOLD, FR-DRV, FR-THM, FR-INP, FR-TEL, NFR-1/2 |
| M6: Per-game profiles, PGO/LTO & signed RC | Per-game overrides, PGO traces, Cross-LTO release, signed arm64-v8a APK | Signed release candidate (the Plan gives no separate exit line; PM proposes "all GATE-C green plus Phase 3 package ready") | FR-CFG, GATE-C12, NFR-11 |
| Phase 3: Adversarial verification | QA, Code Review, AppSec, sequential | GATE-H3 | all NFR, EC |
| Phase 4: Release & ops | CI/CD, SRE runbooks, docs (README, build guide, compatibility matrix, bypass-charging guide, changelog) | GATE-H4 | NFR-10/11/18 |

Sequencing note [PLAN]: M5 (shell) runs in parallel with M3/M4.

---

## 10. Risks & Assumptions

### 10.1 Risks

| ID | Risk | Likelihood | Impact | Mitigation | Owner |
|---|---|---|---|---|---|
| RK-1 | Sustained 30 FPS is not reachable on some priority titles even when cool (A64 JIT maturity, CPU-bound titles). | Med | High | Make NFR-1 title-scoped; PGO; per-game profiles; publish a compatibility matrix with honest status. | Backend / Data & AI |
| RK-2 | A Fold 7 is not available for every check, so thermal thresholds (FR-THM-4), NFR-1 and posture behaviour are unverified beyond the observations in the root `README.md` section "Verified and unverified". | Med | High | Decide OQ-2 at Gate 1; where no device is available, verify to host tests and simulation, label results "unverified on device", and defer device claims to a user sideload. | Eng. Director |
| RK-3 | The thermal ladder oscillates or reacts too late because `AThermal_getThermalHeadroom` at 1 Hz is slow relative to the thermal cliff. | Med | High | Trend-based prediction, hysteresis, dwell; tune on-device; keep Tier 1 early. | Backend |
| RK-4 | SELinux policy or One UI changes break the dual-mapped W^X JIT or the isolated linker namespace for Turnip. | Med | High | Early M2 proof; strict error paths (EC-3); avoid RWX. | Architect |
| RK-5 | Cross-language ThinLTO fails on an LLVM version mismatch between NDK r29 Clang and `rustc`. | Med | Low | Documented fallback to a batched C ABI (Plan). | DevOps |
| RK-6 | Title IDs and tuned values for Forza, Gears, Crysis, Halo Reach are not in the Plan, so profiles cannot be finalized without them. | High | Med | Data & AI gathers from the user's owned copies; mark profiles "provisional" until tested. | Data & AI |
| RK-7 | A 4 GiB cache is large for users' storage. | Med | Med | FR-PLC-4 free-space floor; clear controls; adaptive cap default (OQ-10). | Backend |
| RK-8 | Upstream drift (Canary vs `xenia-edge`) makes patches hard to maintain. | Med | Med | Minimal-diff rule (NFR-17); ADR in Phase 1; submodule pin. | Navigator |
| RK-9 | Distribution policy (Play Store treatment of emulators/JIT, driver loading) may block store release. | Med | Med | Sideload baseline (NG-13); decide at OQ-4/Gate 4. | Eng. Director |
| RK-10 | Bundling a Turnip build triggers license obligations (Mesa MIT) or APK bloat. | Low | Med | Notices screen (NFR-13); OQ-3. | AppSec |
| RK-11 | Pre-rotation blit adds bugs on posture transitions (stale transform, surface lost). | Med | Med | Dedicated posture soak (EC-6); validation layers. | Frontend |
| RK-12 | `panic="abort"` makes any residual panic fatal. | Low | Med | Panic-free FFI edge; fault-injection tests (EC-11). | Backend |
| RK-13 | Third-party code (`libadrenotools`, Oboe, `xbyak_aarch64`) may contain SVE or 4 KB assumptions. | Low | Med | The audit gates cover linked binaries too (GATE-C4, C5). | QA |
| RK-14 | Legal exposure from emulator distribution and user-supplied content. | Low | High | NG-2, NFR-13, no bundled content, a neutral README; legal review before Gate 4 (OQ-9). | Compliance |

### 10.2 Assumptions

| ID | Assumption | If wrong |
|---|---|---|
| AS-1 | The Plan is authoritative for crate names, hardware, titles, gates and flags; items tagged [PM] are proposals. | Re-baseline affected IDs. |
| AS-2 | arm64-v8a is the only ABI, and the Fold 7 kernel page size may be 4 KB (as measured on the tested phone) or 16 KB. | Page-size-agnostic design still holds; only gate parameters change. |
| AS-3 | Users supply their own legally obtained game files and a driver (or use the bundled one per OQ-3). | NG-2 and NFR-13 reassessed. |
| AS-4 | NDK r29 provides the ADPF and Thermal NDK APIs used. | Fallback per EC-13. |
| AS-5 | The Jetpack WindowManager provides adequate posture signals for Cover/Flat/Flex on the Fold 7. | Add direct `Display`/sensor fallbacks (Architect). |
| AS-6 | The Mesa MRs `39874, 44838, 46551` are sufficient for Adreno 830 Vulkan 1.4 bring-up. | Architect re-pins in Phase 1. |
| AS-7 | The thermal numbers in FR-THM-4 and Thermal Mode semantics are starting points, calibrated on-device. | Update thresholds via ADR. |
| AS-8 | "Cool" for NFR-1 means thermal headroom below the Tier 1 entry threshold after a stated warm-up. | Redefine at Gate 2. |
| AS-9 | Single user, single device, local operation; no accounts. | n/a |
| AS-10 | The Plan's "Project Priority" decision (run alongside or pause the crypto paper-trading project) has been resolved by the Director: the crypto project is paused. | No PRD impact. |

---

## 11. Open Questions for Gate 1

Each question has a recommended default so a one-word "approve defaults" is enough. OQ-1 to OQ-4 come straight from the Plan's section 5 (items 1–4); OQ-15 is the Plan's item 5 (project priority), already resolved per AS-10. OQ-5 to OQ-14 are additional decisions surfaced while writing this PRD.

| ID | Question | Options | **Recommended default** | Rationale |
|---|---|---|---|---|
| OQ-1 | **Upstream base**: Xenia Canary or `has207/xenia-edge`? | (a) Canary; (b) xenia-edge; (c) Navigator audits both in Phase 0/1 and an ADR decides | **(c), with Canary as the presumptive base unless the audit finds xenia-edge already carries a working A64Backend/Vulkan FBO path that materially cuts M4 risk.** The Navigator's read-only audit of `A64Backend`, the Vulkan FBO path and `libadrenotools` integration decides, and the ADR is presented at Gate 2. | The Plan's config file is named `xenia-canary.config.toml` and its upstream-hygiene rule favours the more actively maintained, better-documented base. The PM cannot verify upstream state from the Plan, so the choice is made on evidence rather than assumed. |
| OQ-2 | **Physical Fold 7 ADB access** for live QA and PGO runs? | (a) yes, device attached; (b) no, verify to compiled/signed APK plus host/binary tests until the user sideloads | **(a) if at all possible; otherwise (b) with all device-dependent claims labelled "unverified on device".** Where available, expect the user to supply ADB or attach the device for M3, M4, M5 exits, and PGO traces. | NFR-1, EC-1, FR-THM-4 thresholds, EC-6 and PGO profiles all need real hardware; CI/emulator cannot show thermal behaviour. |
| OQ-3 | **Turnip A8xx distribution**: bundled in APK or user-imported? | (a) bundle a pinned known-good ZIP in assets plus allow import; (b) import-only; (c) bundle only | **(a)**: bundle one pinned, SHA-256-verified known-good build (the MR set `39874, 44838, 46551`) as the default, and allow import of others as Unverified/Verified per manifest. | Out-of-box boot for P-1 users; the Driver Manager still serves P-2. Open items: Mesa license notices (NFR-13), APK size, and update cadence (ship updates with app releases; manifest can list additional hashes). |
| OQ-4 | **Release signing / distribution**: local test keystore now, or the user's own keystore? | (a) local generated test keystore for dev and RC, user keystore at Gate 4; (b) wait for the user's keystore; (c) CI-managed keystore / Play App Signing | **(a)**, with the signing step isolated so the Gate 4 swap is a secret change only; the keystore is never committed (`gitleaks` gate). Sideload distribution is the baseline; Play App Signing is deferred until a store decision. | Unblocks reproducible signed-APK work (GATE-C10) now, keeps real keys under the user's control. |
| OQ-5 | **Thermal Mode semantics**: binary toggle or a 3-state selector (e.g., Balanced / Sustained / Performance)? | (a) binary toggle per the Plan; (b) three states | **(a)** for v1 (the Plan says "toggle"); keep the internal API three-state-capable. | Simplest UX; the ladder protects the device either way. |
| OQ-6 | **Thermal ladder thresholds and degraded frame-rate steps** (FR-THM-3/4) | Accept [PM] defaults or require on-device calibration first | **Accept the [PM] defaults as starting values and calibrate in M5 with a device.** | The Plan names the cliff range but no thresholds. |
| OQ-7 | **Priority-title definition of "done"** for NFR-1: which titles must hit 30 FPS cool? | Only NG2 and Fable II (named with Title IDs) vs all five groups | **Gate on NG2 and Fable II; treat Forza, Gears/Crysis/Halo Reach as "best effort, documented in the compatibility matrix".** | Only these two have Title IDs in the Plan, and the A64 backend maturity risk (RK-1). |
| OQ-8 | **Determinism bar** for "deterministic signed APK": byte-identical unsigned content, or identical after signature stripping? | (a) identical unsigned payload; (b) fully identical incl. signature | **(a)**: reproducible unsigned APK (identical hash), signature applied as a final step. | Signatures embed keys and timestamps; (a) satisfies the intent. |
| OQ-9 | **Legal and distribution stance**: README disclaimer and any legal review before Gate 4? | (a) neutral disclaimer plus Compliance review; (b) none | **(a)**. | NG-2, RK-14. |
| OQ-10 | **Pipeline cache cap default**: fixed 4 GiB or adaptive (`min(4 GiB, free-space-based)`, leave ≥ 2 GiB free)? | (a) fixed 4 GiB; (b) adaptive | **(b)**, 4 GiB maximum, user can lower it. | EC-7, RK-7. |
| OQ-11 | **Pause USB PD / bypass-charging**: guidance only, or attempt deep-linking to the Samsung setting? | (a) guidance only; (b) deep-link if a stable intent exists | **(a)**; evaluate deep-link in Phase 1 spike. | The Plan says "guidance". |
| OQ-12 | **Telemetry/privacy**: confirm no `INTERNET` permission in v1? | yes/no | **Yes, no network permission**, diagnostics exported manually. | NFR-14. |
| OQ-13 | **Bare `.so` driver import** in addition to ZIP? | ZIP only vs ZIP + `.so` | **ZIP only for v1**; bare `.so` lacks a manifest/metadata to verify. | Security and verification simplicity; the brief allows either. |
| OQ-14 | **Missing Title IDs** for Forza, Gears, Crysis, Halo Reach profiles (RK-6): who supplies them? | user / Data & AI from public references | **User provides the exact game variants (e.g., Forza Motorsport 4 vs Horizon) from their library; profiles marked provisional until verified.** | The Plan lists titles loosely. |
| OQ-15 | **Project priority** (Plan section 5, item 5) | alongside vs pause the crypto project | **Already resolved: crypto project paused** (per the Director's request). Confirm only. | AS-10. |


*End of document.*
