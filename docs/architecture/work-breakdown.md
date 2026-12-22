# Phase 2–3 Work Breakdown: Xenia Fold 7 APK

This document maps Milestones **M0–M6** (Phase 2) and **Phase 3** (Independent Adversarial Verification) across **Claude Fable** and the firm's specialists, incorporating `UPSTREAM-AUDIT.md` and the Gate 1 decision that host/CI verification needs no connected Galaxy Z Fold 7.

---

## 1. Milestone Dependency Graph

```mermaid
flowchart LR
  G2["GATE 2 Approved"] --> M0A["M0.1 GATE: NDK r29 arm64-v8a Compile Spike (xenia-edge core+cpu+gpu-vulkan)"]
  M0A --> M0B["M0.2: Full Gradle/Cargo Scaffold & CI Scripts"]
  M0B --> M1["M1: 12-Crate Rust Runtime & Hot Paths"]
  M0B --> M5["M5: Fold 7 Compose Shell (Parallel Track)"]
  M1 --> M2["M2: 16 KiB 4.5 GiB Memory Arena & Dual-Mapped W^X JIT"]
  M2 --> M3["M3: Turnip A8xx Loader & Vulkan 1.4 Bring-Up"]
  M3 --> M4["M4: Full A64 Backend & XEX Boot Integration"]
  M4 --> M6["M6: Per-Game Profiles, Cross-LTO/PGO Pipeline & RC APK"]
  M5 --> M6
  M6 --> P3A["Phase 3.1: QA Evaluator"]
  P3A --> P3B["Phase 3.2: Code Reviewer"]
  P3B --> P3C["Phase 3.3: AppSec Engineer"]
  P3C --> G3["GATE 3 Approval"]
```

---

## 2. Detailed Milestone Plan (M0–M6)

### M0 — Foundation, NDK r29 Compile Spike & Reproducible Build
- **Worktree:** `fable/m0-scaffold`
- **Supervising Specialists:** DevOps Engineer (lead), Backend Engineer
- **M0.1 — FIRST GATE (Mandatory before full M0 scaffold):** **NDK r29 `arm64-v8a` Compile Spike** (`UPSTREAM-AUDIT.md §5.1`).
  - Upstream `has207/xenia-edge` has no working Android CMake path (stale 2022 build assumptions; Patch P10 is the highest build risk).
  - Provision pinned native toolchain under `/workspace/toolchains/` (NDK r29 `29.0.14206865`, Temurin JDK `21.0.13.1+2`, SDK CMake `4.4.5` + Ninja `1.13.0`, Rust `1.94.1`, `cargo-ndk 4.1.2`; mirror pins in `docker/Dockerfile.build`) and compile `xenia-core`, `xenia-cpu` (`A64Backend`), `xenia-gpu-vulkan`, and Boost.Context AAPCS64 fibers for `arm64-v8a` (`ANDROID_PLATFORM=android-35`, `-DCMAKE_POLICY_VERSION_MINIMUM=3.5` with `cmake;3.31.6` fallback, `-Wl,-z,max-page-size=16384`, `VK_NO_PROTOTYPES=1`), skipping `xenia-app`/wxWidgets.
  - **Fail-fast rule:** If `xenia-edge` fails to compile under NDK r29 due to unresolvable fiber/C++20/NDK incompatibilities, stop immediately and escalate to Principal Systems Architect to evaluate the documented `xenia-canary` fallback (`ADR-0001`).
- **M0.2 — Full Scaffold & CI Gates:**
  - Two-module Gradle project (`:app`, `:emulator-core`), `rust-toolchain.toml`, Cargo workspace skeleton with all 12 crates, pinned `has207/xenia-edge @ 8f8d7a3c` (compiled from a separate patched checkout; the source tree is not vendored in the repository). `bylaws/libadrenotools @ 8fae8ce` (+ `liblinkernsbypass @ aa39758`) and `oboe` are not vendored; see `ADR-0011`.
  - Wire trivial `hello_from_rust()` JNI/FFI call, `useLegacyPackaging = true`, `VK_NO_PROTOTYPES=1`, 16 KiB linker flags, and `-sve,-sve2` compiler flags.
  - Implement all local CI scripts under `scripts/ci/` (`ci-local.sh`, DevOps-verified `apk_audit.py` behind thin wrappers `check-elf-16kb.sh` / `check-zero-sve.sh` / `check-no-libvulkan.sh`, `repro_check.sh`, `apk_diff.py`, `check-bridge-loc.sh`, `check-unsafe-safety.sh`, `check-no-audiotrack.sh`, `check-no-internet-perm.sh`, `check-no-4kb-hardcode.sh`).
- **Objective DoD (Host/CI):** M0.1 compile spike produces linkable `arm64-v8a` static libs; `ci-local.sh` exits 0; debug APK builds deterministically; `readelf -l` shows `Align 0x4000` on every `LOAD` segment; `llvm-objdump` reports 0 SVE/SVE2 instructions; `DT_NEEDED` has 0 `libvulkan.so`.

### M1 — Rust Runtime & Hot-Path Crates
- **Worktree:** `fable/m1-rust-runtime`
- **Supervising Specialists:** Backend Engineer (lead), Data & AI Engineer (`telemetry_ring`)
- **Scope:**
  - Implement pure-Rust + abstracted-OS logic and FFI exports for `page_size`, `adpf_governor`, `audio_pipeline`, `saf_vfs`, `xex_iso_reader`, `input_mapper`, `telemetry_ring`, `writewatch_tracker`, `pipeline_cache_store`, and `xenia-android-runtime` facade.
  - Write host unit tests (parameterized for 4 KiB / 16 KiB / 64 KiB page sizes), fault-injection tests (disk full, corrupt zstd cache, revoked FD, thermal headroom sweep), and `cargo miri test` suites for all lock-free structures (`audio_pipeline` SPSC, `telemetry_ring`, `writewatch_tracker` bitmap, `pipeline_cache_store` LRU index).
- **Interface Boundary:** Strictly conforms to `contracts/ffi/*.md` and `contracts/telemetry_ring.schema.json`.
- **Objective DoD (Host/CI):** `cargo test --workspace`, `cargo miri test`, `cargo clippy -- -D warnings`, and `ci-local.sh` all pass; telemetry JSON/CSV export validates against `telemetry_ring.schema.json`.

### M2 — 16 KiB 4.5 GiB Memory Arena & Dual-Mapped W^X JIT
- **Worktree:** `fable/m2-memory-jit`
- **Supervising Specialists:** Backend Engineer (lead), Principal Systems Architect
- **Scope:**
  - Apply upstream patches P2 (Rust `page_size` `memfd_create` backing for 4.5 GiB single sparse guest `memfd` + JIT `memfd`), P3 (`writable_executable_memory = false` default on Android forcing dual-mapped RW/RX views with OS-chosen VA fallback), P4 (`FlushCodeRange` on both RW and RX aliases), and P5 (forbid `x18/w18` in `a64_emitter.h` + Capstone unit test).
  - Implement `exception_bridge` async-signal-safe `SIGSEGV`/`SIGBUS` trampoline with `sigaltstack` wrapping upstream `exception_handler_posix.cc` (keeping ARM64 ESR decoding in C++) and feeding dirty-page marks into `writewatch_tracker`.
  - Implement `xenia_memory_bridge.cpp` (< 200 LOC) and negative test simulating `EACCES` on RX `mmap` to verify `RuntimeError::JitWxMappingDenied` (`EC-3`).
- **Objective DoD (Host/CI):** Host Linux tests pass for dual-mapped `memfd` emit/fault/execute, Capstone test proves zero SVE and zero `x18/w18` in emitted JIT bytes, 16 KiB page-fault storm passes, and `ci-local.sh` passes. *Note: the phone the build was run on reports 4 KiB kernel pages. 39-bit VA alias headroom and SELinux AVC behavior are not verified separately on a device.*

### M3 — Turnip A8xx Loader & Vulkan 1.4 Bring-Up
- **Worktree:** `fable/m3-turnip-vulkan`
- **Supervising Specialists:** Backend Engineer (lead), AppSec Engineer (ZIP/SHA-256 audit)
- **Scope:**
  - Implement `turnip_loader` (SHA-256 verify against `driver-manifest.schema.json`, Zip-Slip/symlink/size-bomb protection, arm64 ELF header check, private extraction, optional `TU_DEBUG=sysmem` env toggle prior to load, an isolated-namespace driver load through a hooked loader such as libadrenotools, which is not in the tree, and automatic rollback to last known-good).
  - Apply Patch P1 (inject `void*` handle into `vulkan_instance.cc` instead of `dlopen("libvulkan.so")`; the handle is the Android system loader, see `ADR-0011`) and Patch P7 (expose `vulkan_mid_frame_submission_draws` in `EndSubmissionIfGpuStarved()`, ~10 LOC).
  - Enforce Patch P9 config defaults: `shared_memory_zero_copy = false`, `enable_host_buffer = false` (Turnip lacks `VK_EXT_external_memory_host`).
  - Bundle pinned Turnip A8xx ZIP (>= Mesa `901c006e`, MRs 39874/44838/46551) + manifest in `app/src/main/assets/drivers/`.
  - Implement `vulkan_loader_bridge.cpp` (< 200 LOC) exposing the loader handle. `pipeline_cache_store` is not connected to the core.
- **Objective DoD (Host/CI):** Unit tests prove Zip-Slip rejection, SHA-256 mismatch blocking, `TU_DEBUG=sysmem` toggle propagation, rollback state machine, and driver-UUID cache invalidation; `check-no-libvulkan.sh` and `ci-local.sh` pass. *Note: the phone's own Adreno 830 driver rendered one title; the custom Turnip path and GMEM vs sysmem visual verification were not run on the phone and are **unverified on device**.*

### M4 — Full A64 Backend & Retail XEX Boot Integration
- **Worktree:** `fable/m4-a64-bringup`
- **Supervising Specialists:** Backend Engineer (lead), Codebase Navigator (upstream patch minimality)
- **Scope:**
  - Wire `XE_ARCH_ARM64`, `A64Backend` (`x19`=BackendCtx, `x20`=PPCContext*, `x21`=membase, `x22–x28` allocatable), VEC128 context promotion & `DeadCRStoreEliminationPass`, inline `MRS CNTVCT_EL0` guarded on `CNTFRQ_EL0 == 19.2 MHz` (`clock_no_scaling = true`, `clock_source_raw = true`), optional Patch P6 (`getauxval`), and `xenia_telemetry_bridge.cpp` (< 200 LOC). Audio output is the host's `RustAudioDriver` (`emulator-core/src/main/cpp/host/host_audio.cc`); there is no P8 and no upstream audio patch.
  - Build the C++ emulator host (`emulator-core/src/main/cpp/host/`, `ADR-0011`): window, ImGui drawer, emulator thread, audio system, input driver, launch, pause and stop, and the Vulkan loader baseline. The design is in `system-design.md` section 7 and the commands and results recorded on the build host are in `m4-verification.md`.
  - Verify synthetic XEX/ISO loader integration test (no copyrighted ROMs, `NG-2`).
- **Objective DoD (Host/CI):** Cross-compiled `arm64-v8a` `libxenia_android_core.so` links cleanly with zero SVE/SVE2, 16 KiB ELF alignment, zero `libvulkan.so`, and synthetic XEX parse/dispatch host tests pass. *Note: one retail disc image (title ID `4156084E`) booted and reached gameplay on a Galaxy Z Fold 7; other titles, framerate as a benchmark and the Oryon `CNTFRQ_EL0` runtime check are **unverified on device**.*

### M5 — Fold 7 Compose Shell & Polish *(Runs in parallel with M3/M4)*
- **Worktree:** `fable/m5-android-shell`
- **Supervising Specialists:** Frontend Engineer (lead), UI/UX Design Engineer
- **Scope:**
  - Implement `:app` Kotlin/Compose UI: SAF Game Library, Driver Manager (Verified/Unverified/Mismatch badges, ZIP import, `TU_DEBUG=sysmem` fallback toggle, rollback), Jetpack WindowManager postures (Cover, Flat, Flex split with user toggle), pre-rotation presenter blit wiring (`preTransform = currentTransform`), Thermal Mode toggle, Samsung bypass-charging guidance card, controller mapping UI, optional Telemetry HUD, settings (adaptive cache cap/clear, per-game config overrides, diagnostic ZIP export, third-party notices), WCAG AA contrast.
  - Implement thin Layer 5 JNI bridges (`lifecycle_jni.cpp`, `surface_jni.cpp`, `saf_fd_jni.cpp`, `input_ndk_bridge.cpp`, each < 200 LOC). The on-screen touch controller (PRD `FR-INP-6`) is not implemented; input is from physical gamepads.
- **Objective DoD (Host/CI):** `./gradlew :app:testDebugUnitTest :app:assembleDebug` passes; `check-no-audiotrack.sh`, `check-no-internet-perm.sh`, and `ci-local.sh` pass; JVM tests verify config precedence (`user > per-game > base`), posture layout state, and driver manifest parsing. *Note: hinge posture transitions and long cool soaks were not run on the phone and are **unverified on device**.*

### M6 — Per-Game Profiles, Cross-LTO/PGO Pipeline & Release Candidate APK
- **Worktree:** `fable/m6-opt-release`
- **Supervising Specialists:** Data & AI Engineer, Backend Engineer, DevOps Engineer
- **Scope:**
  - Ship `xenia-canary.config.toml` and per-game overrides (`544307D5` Ninja Gaiden 2, `4D5307F1` Fable II, plus provisional templates for Forza, Gears, Crysis, Halo Reach marked `provisional = true` per `OQ-14`).
  - Configure and verify both release Cargo profiles (`release-cross-lto` primary with Rust `1.94.1` + NDK r29 Clang 21 ThinLTO, and `release-fat-fallback` with `lto = "fat"` + batched C ABI per `ADR-0006`), split DWARF archival, and `scripts/pgo/ingest-profdata.sh` (keeping Rust LLVM 21.1.8 and C++ LLVM 21.0.0 profile sets separate) for future user-collected Fold 7 `.profraw` traces.
  - Produce deterministic unsigned release APK + locally signed RC APK (user keystore reserved for Gate 4).
- **Objective DoD (Host/CI):** `scripts/ci/repro_check.sh` confirms identical unsigned APK SHA-256 across two clean clones in different paths (`-ffile-prefix-map` + `--remap-path-prefix`); split DWARF symbols archived; all `GATE-C1..C11` green; release notes explicitly list device-unverified items.

---

## 3. Phase 3 — Sequential Adversarial Verification

Run strictly in order after M6 merges; Claude Fable only applies targeted fixes for filed findings:
1. **QA Evaluator:** Executes full host/CI verification suite (`GATE-C1..C11`), Miri, Capstone JIT SVE/`x18` test, parameterized page-size & fault-injection tests, determinism check, and compiles an honest **Verification Matrix** separating *Host/CI Verified* from *Unverified on Device*.
2. **Code Reviewer:** Audits all diffs for neatness, `< 200 LOC` bridge compliance, `// SAFETY:` comments, lock-free ordering, upstream Xenia patch minimalism (the queue in `third_party/patches/xenia/README.md`), and zero host-path leaks.
3. **AppSec Engineer:** Audits Turnip ZIP extraction / Zip-Slip / SHA-256 enforcement, W^X dual-map compliance, SAF least-privilege, zero `INTERNET` / `MANAGE_EXTERNAL_STORAGE`, `cargo-audit`, `gitleaks`, and third-party license notices.
