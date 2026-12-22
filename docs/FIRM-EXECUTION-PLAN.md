# Software Firm + Claude Fable Execution Plan: Xenia Fold 7 APK
**Clean Hybrid C++/Rust Xbox 360 Emulator for Samsung Galaxy Z Fold 7 (Snapdragon 8 Elite / Adreno 830)**

- **Orchestrator:** Engineering Director (Chief Orchestrator)
- **Implementation Engine:** Claude Fable (executing scoped, contract-bound worktrees)
- **Firm Roster:** All 13 specialists across Intake, Architecture, Parallel Generation, Adversarial Verification, and Release/Ops
- **Baseline Input:** `Engineering Plan: Xenia Fold 7 APK` (Hybrid C++/Rust, 6-layer architecture, NDK r29, 16 KB pages, Turnip A8xx, ADPF + Thermal API, AAudio/Oboe)
- **Workflow Mode:** Standing 5-Phase / 4-Gate Software Firm Process (currently in **Plan Mode** ahead of **Gate 1**)

---

## 1. How the Software Firm Uses Claude Fable

Claude Fable is our high-throughput implementation agent, not an unsupervised solo coder. The firm surrounds Claude Fable with specs, hard FFI/build contracts, automated static checks, and independent adversarial review so the resulting APK is **neat, modular, and maximally optimized**:

1. **Specs & Contracts Before Code:** Product Manager and Principal Systems Architect lock the PRD, `AGENTS.md`, `cxx` FFI boundaries, memory map, and pinned toolchain matrix before Claude Fable writes a line of code.
2. **Scoped Worktree Dispatch:** Engineering Director dispatches Claude Fable one bounded workstream/milestone at a time on isolated git worktrees (`fable/<milestone>-<slug>`), paired with exact acceptance tests, LOC caps (< 200 LOC per C++ bridge), and hardware/ABI invariants.
3. **Hard Automated Guardrails on Every Commit:** Every Claude Fable deliverable must pass local CI checks before handoff: `cargo clippy -- -D warnings`, `cargo miri` (on pure-Rust lock-free data structures), `readelf -l` 16 KB ELF alignment (`0x4000`), `llvm-objdump` zero-SVE/SVE2 verification, zero direct `libvulkan.so` linkage, and a clean Gradle + CMake + Cargo build.
4. **Independent Adversarial Verification:** Claude Fable never signs off on its own work. QA Evaluator, Code Reviewer, and AppSec Engineer audit every diff, unsafe block, SELinux W^X mapping, and live Fold 7 benchmark trace sequentially and independently.

---

## 2. Expanded Rust Optimization Strategy

Keep **Xenia Core** (PPC frontend, HIR, `xbyak_aarch64` A64 emitter, Vulkan command processor, `xboxkrnl`/`xam` HLE) in **C++**. Move every Android runtime layer and safety/concurrency-critical hot path into a single Cargo workspace (`emulator-core/src/main/rust/`) exposed over a thin, batched `cxx` / `#[repr(C)]` boundary.

### A. Baseline Rust Crates (from the spec)
| Crate / Module | Responsibility | Optimization Win |
|---|---|---|
| `xenia-android-runtime` | Top-level `cxx`/C FFI facade, lifecycle, panic-free error codes | Batched frame/event calls avoid per-draw FFI overhead |
| `adpf_governor` | Closed-loop ADPF + `AThermal_getThermalHeadroom` (1 Hz poll) + two-tier thermal ladder | Zero-alloc state machine prevents thermal cliff at 38–43 °C |
| `audio_pipeline` | Exclusive LowLatency AAudio/Oboe, 16000/3 µs XMA2 pump, lock-free SPSC ring, underrun fade, BT reconnect | Deterministic real-time callback with zero heap allocs or locks |
| `saf_vfs` | SAF Document Tree → `pread`, `memfd` wrappers | Eliminates JVM byte-array copies across JNI |
| `turnip_loader` | SHA-256 driver ZIP verify, private extract, sealed-`memfd` load in a `sphal`-parented linker namespace (libadrenotools is not in the tree) | Verified rootless Turnip A8xx load before any Vulkan call |
| `page_size` | Runtime `sysconf(_SC_PAGESIZE)` queries, 16 KB alignment & dual-mapped W^X `memfd` helpers | Single source of truth for 16 KB compliance; zero hardcoded 4 KB assumptions |
| `exception_bridge` | Async-signal-safe `SIGSEGV` trampoline into C++ MMIO/writewatch | Strictly audited minimal `unsafe` surface |

### B. Additional High-Leverage Rust Optimization Crates (New)
| Crate / Module | Responsibility | Why Rust Wins Here |
|---|---|---|
| `writewatch_tracker` | Lock-free dirty-page bitmap + coalesced dirty-range merger for GPU uploads | ARMv8.1 LSE atomics + NEON `ctz`/bit-scanning coalesce adjacent dirty pages, directly attacking the main-memory bandwidth bottleneck |
| `pipeline_cache_store` | 4 GiB LRU `VkPipelineCache` & SPIR-V blob store (`mmap`, `xxh3`, `zstd`, atomic rename, background flush thread) | Eliminates shader-compilation hitching and cache corruption without stalling the render thread |
| `xex_iso_reader` | Zero-copy `pread` + read-ahead prefetch ring for ISO/GOD/XEX asset streaming over SAF FDs | Cuts I/O stalls in open-world streaming titles (GTA IV, RDR, Forza) |
| `input_mapper` | Native `AInputEvent` controller merger (`AXIS_*TRIGGER` + `AXIS_*BRAKE/GAS`), deadzone curves, haptics | Sub-millisecond input path off the JVM/UI thread |
| `telemetry_ring` | Lock-free ring buffer for frame time, CPU/GPU work duration, thermal headroom, GMEM/FBO counters, JIT cache usage | Feeds ADPF governor, Compose HUD, and benchmark CSV/JSON dumps with zero GC pauses |

### C. Rust + C++ Compiler & Linker Optimizations (`arm64-v8a`)
- **Target flags (Rust):** `RUSTFLAGS="-C target-feature=+crc,+dotprod,+fp16,+lse,-sve,-sve2 -C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-Wl,-z,common-page-size=16384"` (strictly ARMv8.7-A / Oryon Gen 2 safe; zero SVE/SVE2).
- **Release profile:** `opt-level = 3`, `lto = "fat"` (with `lto = "thin"` for fast dev builds), `codegen-units = 1`, `panic = "abort"`, `strip = "symbols"` (preserving split DWARF symbols for crash symbolication).
- **Cross-Language ThinLTO (Phase 2 optimization pass):** Align NDK r29 Clang LLVM version with `rustc` LLVM version where compatible to enable cross-FFI inlining on `on_frame_presented`, `writewatch_tracker`, and `audio_pipeline` hooks; fall back cleanly to batched C ABI if LLVM versions diverge.
- **PGO (Profile-Guided Optimization):** Collect profiles from representative 60-second traces (GTA IV, RDR, Forza, Halo Reach, Ninja Gaiden 2) and rebuild both the Rust staticlib and C++ core with PGO for release APKs.
- **FFI Hygiene Rules:** `#![deny(unsafe_op_in_unsafe_fn)]`, every `unsafe` block requires a one-line `// SAFETY:` comment + unit test where feasible, zero per-instruction or per-draw-call FFI crossings, and all C++ Android bridges kept under 200 LOC.

---

## 3. Full Software Firm Role Matrix (All 13 Specialists + Claude Fable)

| Role | Primary Responsibility on Xenia Fold 7 APK | Interaction with Claude Fable |
|---|---|---|
| **Engineering Director** | Orchestrates phases, enforces Gates 1–4, dispatches Claude Fable worktrees, resolves cross-team conflicts, tracks state | Issues bounded milestone briefs and merges approved work |
| **Product Manager** | Expands spec into PRD: user stories (Fold postures, Driver Manager, Thermal Mode, SAF library, controller mapping), edge cases, acceptance criteria, non-functionals | Defines "done" for every feature Fable builds |
| **Principal Systems Architect** | Locks toolchain matrix (NDK r29, CMake, AGP, Rust toolchain, Mesa Turnip MR pins), ADRs, `cxx` FFI contracts, memory layout (`0xE0000000` + `0x1000` emitter offset), `AGENTS.md` | Authors the exact contracts and `AGENTS.md` rules Fable must obey |
| **Codebase Navigator** *(read-only)* | Indexes upstream Xenia Canary / `has207/xenia-edge`, maps `A64Backend`, Vulkan FBO path, audio/memory hooks, and identifies minimal invasive patch points | Gives Fable exact file/symbol maps so upstream diffs stay tiny and clean |
| **UI/UX Design Engineer** | Designs Compose UI for Galaxy Z Fold 7 postures (Cover, Unfolded Flat, Half-opened Flex/Tabletop), Thermal Mode toggle, Driver Manager (SHA-256 status), HUD overlay, WCAG AA | Supplies design tokens, posture layouts, and component specs to Frontend/Fable |
| **Frontend Engineer** | Owns Layer 6 (`:app` Kotlin / Jetpack Compose), Jetpack WindowManager postures, pre-rotation presenter blit, SAF picker, Driver Manager UI, controller UI | Guides/reviews Fable's Kotlin/Compose implementation and owns UI tests |
| **Backend Engineer** | Owns Layer 3–5 native integration: `xenia-android-runtime` FFI, `page_size`, dual-mapped W^X JIT, `exception_bridge`, `saf_vfs`, `xex_iso_reader`, `turnip_loader`, `audio_pipeline` | Directs Fable's Rust + thin C++ bridge worktrees and reviews FFI/concurrency safety |
| **Data & AI Engineer** | Owns `telemetry_ring` schema, automated benchmark/frame-pacing/thermal regression pipeline, PGO profile curation, and per-game `xenia-canary.config.toml` tuning (NG2, Fable II, Forza, Gears/Crysis/Halo Reach) | Feeds measured profiling data back into Fable's optimization passes |
| **QA Evaluator** | Builds unit/integration/device test harness: 16 KB page-size tests, Miri concurrency tests, ELF/SVE binary audits, Fold 7 ADB live soak tests (30 FPS cool + thermal ladder + BT audio reconnect + Fold posture switches) | Adversarially tests Fable's APKs with screenshot/trace proof |
| **Code Reviewer** | Audits every PR diff for neatness, < 200 LOC bridge limit, `unsafe` justifications, upstream Xenia diff minimalism, lock-free correctness, and zero host-path assumptions | Blocks messy or over-coupled Fable PRs before Gate 3 |
| **AppSec Engineer** | Audits Turnip ZIP SHA-256 verification & path-traversal safety, SELinux W^X dual-mapped JIT compliance, SAF permission scoping, signing key hygiene, `cargo-audit` / CVE pinning, `gitleaks` | Signs off on security & Play/sideload safety before Gate 3 |
| **DevOps Engineer** | Authors reproducible build container (NDK r29 + Rust + `cargo-ndk` + CMake + Gradle), CI pipeline (build, clippy, miri, 16 KB ELF check, SVE scan, APK signing), artifact publishing | Gives Fable a single reproducible `./gradlew` + CI command |
| **SRE Agent** | Sets up crash symbolication (split DWARF / tombstones), ANR/thermal telemetry collection, soak-test alerting, and performance budget dashboards (FPS, 1% lows, thermal headroom, RSS) | Monitors release-candidate soak runs and files regressions |
| **Technical Writer** | Maintains `README.md`, build-from-source guide, FFI/architecture docs, compatibility list, bypass-charging user guide, changelogs, and distills reusable Android+Rust+C++ skills | Documents the final release package for Gate 4 |

---

## 4. Phased Execution Plan & Human Gates

### Phase 0 — Intake & Clarification (Plan Mode)
- **Active Agents:** Product Manager, Codebase Navigator (quick upstream viability check on Xenia Canary vs `has207/xenia-edge`).
- **Deliverables:** `PRD.md` covering all 6 layers, Fold 7 postures, Driver Manager, Thermal Mode, SAF library, controller mapping, performance/thermal acceptance criteria, and open questions.
- **GATE 1 (Human Approval):** Present PRD + open decisions. **No architecture or coding starts until approved.**

### Phase 1 — Architecture, Contracts & Toolchain Lock
- **Active Agents:** Principal Systems Architect, Codebase Navigator (read-only audit of upstream Xenia `A64Backend` + Vulkan FBO + `libadrenotools`), DevOps Engineer (toolchain matrix feasibility).
- **Deliverables (`docs/architecture/`):**
  - ADRs: upstream base (Canary vs `xenia-edge`), `cxx` vs C ABI boundary, 16 KB memory map (`0xE0000000` emitter offset), dual-mapped W^X JIT, Turnip A8xx pin (`MR 39874, 44838, 46551`), expanded Rust crates, Cross-LTO/PGO strategy.
  - Exact `cxx` / `#[repr(C)]` FFI contract headers and `telemetry_ring` schema.
  - Repo layout (`:app` + `:emulator-core` + `emulator-core/src/main/rust/`) and strict `AGENTS.md` for Claude Fable.
  - Pinned toolchain versions (AGP, Gradle, NDK r29, CMake, Rust `rust-toolchain.toml`, `cargo-ndk`, Mesa Turnip commits).
- **GATE 2 (Human Approval):** Present architecture package + `AGENTS.md`. **No Claude Fable code generation starts until approved.**

### Phase 2 — Parallel Implementation (Generators + Claude Fable)
Mapped directly to the spec's 7 build milestones (M0–M6), executed by Claude Fable in isolated worktrees under specialist supervision:

1. **M0 — Foundation & Reproducible Build** *(DevOps + Backend → Claude Fable `fable/m0-scaffold`)*
   - Two-module Gradle project (`:app` + `:emulator-core`), pinned NDK r29/CMake, Cargo workspace + `cargo-ndk`, upstream Xenia submodule, trivial `hello_from_rust()` FFI, `useLegacyPackaging = true`, `VK_NO_PROTOTYPES=1`, 16 KB linker flags, and local CI script (including 16 KB ELF + zero-SVE binary checks).
   - *Exit:* Clean `./gradlew assembleDebug` + green binary-audit checks.
2. **M1 — Rust Runtime & Hot-Path Crates** *(Backend + Data/AI → Claude Fable `fable/m1-rust-runtime`)*
   - Implement `page_size`, `adpf_governor`, `audio_pipeline` (16000/3 µs Oboe Exclusive SPSC), `saf_vfs`, `xex_iso_reader`, `input_mapper`, `telemetry_ring`, `writewatch_tracker`, and `pipeline_cache_store` with full unit + Miri tests.
   - *Exit:* Debug APK boots, logs live thermal headroom, passes Miri + unit suites.
3. **M2 — Memory Arena & Dual-Mapped W^X JIT** *(Backend + Architect → Claude Fable `fable/m2-memory-jit`)*
   - 512 MiB `memfd` physical aliases, `0xE0000000` mapped at offset 0 with `+0x1000` in A64 emitter, dual-mapped RW/RX `memfd` code cache + `__builtin___clear_cache`, `exception_bridge` SIGSEGV trampoline, `AHardwareBuffer` zero-copy path with `writewatch_tracker` fallback.
   - *Exit:* 16 KB kernel boots cleanly; JIT emits & executes test blocks without SELinux violations.
4. **M3 — Turnip A8xx Loader & Vulkan 1.4 Bring-Up** *(Backend → Claude Fable `fable/m3-turnip-vulkan`)*
   - `turnip_loader` (SHA-256 verify + sealed-`memfd` load; libadrenotools is not in the tree), Vulkan FBO path (`render_target_path_vulkan = "fbo"`), 1× scale for 10 MiB eDRAM in 12 MB GMEM, `vulkan_mid_frame_submission_draws = 1312` (the value in the code), `pipeline_cache_store` integration.
   - *Exit:* Verified Turnip load and rendered frame on Fold 7 / Vulkan test harness.
5. **M4 — Full A64 Backend & First Bootable Title** *(Backend + Codebase Navigator → Claude Fable `fable/m4-a64-bringup`)*
   - `XE_ARCH_ARM64` + `A64Backend` (`x19` = A64BackendContext, `x20` = PPCContext*, `x21` = membase, HIR context promotion & DSE, inline `MRS CNTVCT_EL0` × 125/48), first retail XEX boot.
   - *Exit:* Representative XEX / Ninja Gaiden 2 boots to gameplay.
6. **M5 — Fold 7 Compose Shell & Polish** *(UI/UX + Frontend in parallel with M3/M4 → Claude Fable `fable/m5-android-shell`)*
   - Jetpack Compose game library, SAF picker, Driver Manager (SHA-256 status + known-good Turnip import), WindowManager postures (Flat / Half-opened / Cover), pre-rotation presenter blit, Thermal Mode toggle, bypass-charging guidance, controller mapper UI, HUD powered by `telemetry_ring`.
   - *Exit:* 30 FPS sustained while cool, graceful ADPF thermal ladder, clean Fold posture transitions.
7. **M6 — Per-Game Profiles, PGO/LTO & Signed Release Candidate** *(Data/AI + Backend + DevOps → Claude Fable `fable/m6-opt-release`)*
   - Ship `xenia-canary.config.toml` + per-game overrides (NG2 `544307D5`, Fable II `4D5307F1`, Forza, Gears/Crysis/Halo Reach), run PGO trace collection + Cross-LTO release build, generate signed `arm64-v8a` release APK.

### Phase 3 — Sequential, Independent Adversarial Verification
Run strictly in sequence after Phase 2 milestones land; Claude Fable only fixes findings raised here:
1. **QA Evaluator:** Runs full test suite (unit, Miri, 16 KB ELF alignment, zero-SVE objdump audit, zero `libvulkan.so` linkage), plus Fold 7 hardware/emulator soak tests (30 FPS cool, thermal cliff behavior, BT audio reconnect, posture switches) with attached proof.
2. **Code Reviewer:** Audits every PR diff for neatness, < 200 LOC C++ bridges, `unsafe` comments, lock-free correctness, upstream patch cleanliness, and no host-path leaks.
3. **AppSec Engineer:** Audits Turnip ZIP extraction & SHA-256 verification, SELinux W^X compliance, SAF scoping, signing/secrets hygiene, and dependency CVEs (`cargo-audit`, `gitleaks`).
- **GATE 3 (Human Approval):** Present test proof, benchmark telemetry, review comments, security findings, and PRs. Wait for approval or requested fixes.

### Phase 4 — Release & Operations
- **DevOps Engineer:** Finalizes CI/CD release workflow, reproducible build container, deterministic signed APK build, and split-symbol archival.
- **SRE Agent:** Sets up crash/tombstone symbolication, thermal/FPS regression baselines, and soak monitoring runbooks.
- **Technical Writer:** Ships `README.md`, build guide, compatibility matrix, bypass-charging guide, changelog, and distills reusable Android-NDK + Rust hybrid skills.
- **GATE 4 (Human Approval):** Present final signed APK, compatibility/efficacy benchmarks, and release package for go-ahead.

---

## 5. Open Decisions to Confirm Before Starting Phase 0

1. **Upstream Xenia Base:** Pin to `xenia-canary` or `has207/xenia-edge` (or let Codebase Navigator audit both in Phase 0/1 and recommend)?
2. **Physical Galaxy Z Fold 7 Access:** Will you connect a Fold 7 via ADB for live QA/PGO runs, or should Phase 2–3 verify up to compiled/signed APK + binary/host tests until you sideload on-device?
3. **Turnip Driver Distribution:** Ship a pinned known-good Turnip A8xx ZIP bundled in assets (with SHA-256 verify) or require user import via the in-app Driver Manager?
4. **Release Signing:** Generate a local test release keystore for now, or wait for your own signing keystore at Gate 4?
5. **Project Priority:** Run this alongside the Crypto Stochastic Paper-Trading System (which is currently in Phase 2), or pause that project while the firm focuses on Xenia Fold 7?
