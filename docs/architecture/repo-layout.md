# Monorepo Layout: Xenia Fold 7 APK

This document describes the repository tree. All paths referenced in `AGENTS.md`, `work-breakdown.md`, and CI scripts map directly to this tree.

```text
xenia-fold7-apk/
├── AGENTS.md                                  # Strict implementation & CI rules
├── README.md                                  # Build-from-source guide, neutral legal disclaimer
├── CHANGELOG.md                               # The one place for history
├── settings.gradle.kts                        # Includes :app and :emulator-core
├── build.gradle.kts                           # Root Gradle config (pinned AGP, Kotlin, Compose)
├── gradle.properties                          # Reproducible Gradle flags
├── gradle/
│   ├── libs.versions.toml                     # Version catalog (AGP, Kotlin, Compose, WindowManager, JUnit)
│   └── wrapper/
│       └── gradle-wrapper.properties          # Pinned Gradle version + SHA-256
├── rust-toolchain.toml                        # Pinned Rust 1.94.1 + rustfmt/clippy/rust-src/llvm-tools + aarch64-linux-android
├── Dockerfile                                 # Link to docker/Dockerfile.build
│
├── .github/workflows/
│   └── ci-release.yml
│
├── app/                                       # Layer 6 — :app (Kotlin / Jetpack Compose Android Shell)
│   ├── build.gradle.kts                       # arm64-v8a only, useLegacyPackaging = true, sideload signing property
│   └── src/
│       ├── main/
│       │   ├── AndroidManifest.xml            # No INTERNET, no MANAGE_EXTERNAL_STORAGE
│       │   ├── res/                           # drawable, mipmap-anydpi, xml
│       │   ├── assets/
│       │   │   ├── drivers/
│       │   │   │   ├── driver-manifest.json   # Canonical live manifest (schema 1.0.0); validated by contracts/driver-manifest.schema.json
│       │   │   │   └── turnip-a8xx-pinned.zip # Pinned SHA-256-verified Turnip A8xx package (a Mesa HAL module; needs a hooked loader, see ADR-0011)
│       │   │   └── profiles/
│       │   │       ├── xenia-canary.config.toml   # Base profile, passed to the host as TOML text at launch
│       │   │       └── games/                 # Per-Title-ID presets (<TITLEID>.toml) and README.md; settings, not test results
│       │   └── kotlin/com/xenia/fold7/
│       │       ├── MainActivity.kt, AppContainer.kt, XeniaApplication.kt
│       │       ├── core/                      # Key-value store
│       │       ├── nativebridge/              # Kotlin side of the runtime API, lifecycle, fallback policy, fakes for tests
│       │       ├── library/                   # Title scanner, SAF tree picker, descriptor hand-off, library screen
│       │       ├── drivers/                   # Driver Manager (SHA-256 verification, registry, "Vulkan driver in use" card)
│       │       ├── emulation/                 # Play screen, TitleLauncher (presets, launch), TitlePauser, core status
│       │       ├── fold/                      # Posture mapping, game layout planner, pre-rotation
│       │       ├── thermal/                   # Thermal Mode screen and bypass-charging guide
│       │       ├── input/                     # Gamepad routing and controller remapping (physical gamepads only)
│       │       ├── telemetry/                 # Telemetry HUD model, overlay, native snapshot parser
│       │       └── ui/                        # Navigation, shell layout, components, Material 3 theme tokens
│       └── test/kotlin/com/xenia/fold7/       # JVM unit tests
│
├── emulator-core/                             # Layers 2–5 — :emulator-core Android Library Module
│   ├── build.gradle.kts                       # NDK r29, CMake + cargo-ndk wiring, xeniaUpstreamBuild task, 16 KiB flags
│   └── src/main/
│       ├── kotlin/com/xenia/fold7/nativebridge/
│       │   └── NativeRuntime.kt               # JNI declarations
│       ├── cpp/
│       │   ├── CMakeLists.txt                 # Builds libxenia_android_core.so; host_stub.cc without an upstream tree
│       │   ├── cmake/
│       │   │   ├── android-ndk.cmake          # Patch P10: NDK r29 arm64-v8a toolchain wiring, skip xenia-app/wx
│       │   │   └── xenia-upstream.cmake       # Links the patched upstream archives, the Rust runtime and host/*.cc (ADR-0011)
│       │   ├── bridges/                       # Layer 5 — JNI/NDK bridges, 11 files, each < 200 LOC
│       │   │   ├── lifecycle_jni.cpp, surface_jni.cpp, saf_fd_jni.cpp, driver_jni.cpp
│       │   │   ├── input_ndk_bridge.cpp, aaudio_bridge.cpp, adpf_ndk_bridge.cpp
│       │   │   ├── vulkan_loader_bridge.cpp, xenia_memory_bridge.cpp, xenia_telemetry_bridge.cpp
│       │   │   └── jni_utf8.h
│       │   ├── host/                          # C++ emulator host (ADR-0011)
│       │   │   ├── host.cc                    # Lifecycle, UI/emulator/pause/watcher threads, xe_host_* entry points
│       │   │   ├── host_ui.cc, host_ui.h      # UI loop and Window over the ANativeWindow, display-rate vote
│       │   │   ├── host_audio.cc, host_audio.h  # RustAudioSystem / RustAudioDriver
│       │   │   ├── host_input.cc, host_input.h  # AndroidInputDriver
│       │   │   └── host_stub.cc               # Not-linked implementation (XE_STATUS_CORE_NOT_LINKED)
│       │   └── include/
│       │       ├── xenia_android_ffi.h        # C ABI of the Rust runtime (xe_rt_* and subsystem calls), documented in contracts/ffi/
│       │       └── xenia_host.h               # C ABI of the emulator host (xe_host_*)
│       │
│       └── rust/                              # Layer 4 — Single Cargo Workspace (14 Crates; external crates only per ADR-0012)
│           ├── Cargo.toml                     # Workspace manifest + release, release-cross-lto & release-fat-fallback profiles
│           ├── Cargo.lock
│           ├── .cargo/config.toml             # aarch64-linux-android rustflags (+crc,+dotprod,+fp16,+lse,-sve,-sve2, 16 KiB)
│           └── crates/
│               ├── xenia-android-runtime/     # Crate 1: xe_rt_* facade, lifecycle, title resolution, error codes
│               ├── adpf_governor/             # Crate 2: ADPF + AThermal two-tier ladder
│               ├── audio_pipeline/            # Crate 3: AAudio + SPSC ring
│               ├── saf_vfs/                   # Crate 4: SAF FD -> pread + memfd wrappers
│               ├── turnip_loader/             # Crate 5: SHA-256 ZIP verify, Zip-Slip guard, load-failure reasons, TU_DEBUG=sysmem
│               ├── page_size/                 # Crate 6: sysconf(_SC_PAGESIZE), 16 KiB alignment, guest and JIT memfd
│               ├── exception_bridge/          # Crate 7: Async-signal-safe SIGSEGV wrapper
│               ├── writewatch_tracker/        # Crate 8: Lock-free dirty-page bitmap
│               ├── pipeline_cache_store/      # Crate 9: Adaptive LRU pipeline cache store (not connected to the core)
│               ├── xex_iso_reader/            # Crate 10: Zero-copy pread + read-ahead prefetch ring
│               ├── input_mapper/              # Crate 11: Native AInputEvent merger, deadzone curves
│               └── telemetry_ring/            # Crate 12: Lock-free ring buffer + CSV/JSON export
│
├── third_party/
│   ├── README.md                              # Upstream pins
│   └── patches/xenia/                         # Patch queue (README.md lists it and is authoritative); the upstream tree itself is not vendored
│
├── contracts/                                 # Machine-validated schemas
│   ├── telemetry_ring.schema.json
│   ├── config.schema.json
│   └── driver-manifest.schema.json
│
├── scripts/
│   ├── ci/
│   │   ├── ci-local.sh                        # Single-command local gate runner (GATE-C1..C11)
│   │   ├── apk_audit.py                       # Binary audit (CHECKS=C4,C5,C6,APK)
│   │   ├── check-elf-16kb.sh                  # GATE-C4
│   │   ├── check-zero-sve.sh                  # GATE-C5
│   │   ├── check-no-libvulkan.sh              # GATE-C6
│   │   ├── check-bridge-loc.sh                # GATE-C7: every emulator-core/src/main/cpp/bridges/*.cpp < 200 LOC
│   │   ├── check-unsafe-safety.sh             # GATE-C8
│   │   ├── check-no-audiotrack.sh             # GATE-C9
│   │   ├── check-no-internet-perm.sh          # NFR-14
│   │   ├── check-no-4kb-hardcode.sh           # EC-2
│   │   ├── check-apk-determinism.sh, repro_check.sh, apk_diff.py   # GATE-C10
│   │   ├── audit-selftest.sh, sve_oneliner.sh
│   │   └── provision-toolchains.sh, toolchain-env.sh, toolchain-pins.env, _lib.sh
│   ├── ci-local.sh, repro_check.sh, apk_audit.py, apk_diff.py   # Forwarders to scripts/ci/
│   ├── smoke/
│   │   └── make_synthetic_guest.py            # Synthetic guest fixtures (PowerPC ELF, disc images, XEX2 header, invalid file)
│   ├── ops/
│   │   └── adb-collect-diagnostics.sh
│   ├── pgo/
│   │   └── ingest-profdata.sh                 # Merges user-supplied .profraw traces via llvm-profdata for PGO builds
│   ├── release/
│   │   └── sign-release-apk.sh
│   ├── xenia-shader-cc-py                     # Shader compiler wrapper script for the upstream build
│   └── xenia-shader-cc.cmd                    # Windows wrapper for the shader compiler script
│
├── tools/
│   └── data-pipeline/                         # Python: telemetry validation, config validation, PGO ingest (with tests and fixtures)
│
├── docker/
│   └── Dockerfile.build                       # Reproducible build container
│
└── docs/
    ├── PRD.md, FIRM-EXECUTION-PLAN.md, UPSTREAM-AUDIT.md, LESSONS-LEARNED-v0.1.md
    ├── spikes/                                # Historical spike records
    ├── operations/                            # fold7-sideload-verification.md, telemetry-observability-runbook.md
    └── architecture/                          # Architecture package
        ├── README.md, AGENTS.md
        ├── system-design.md, repo-layout.md, work-breakdown.md, risks-and-open-questions.md
        ├── toolchain-matrix.md, devops-toolchain-check.md
        ├── wolfram-derivations.md             # Derived constants
        ├── m4-verification.md                 # Commands and results recorded on the build host
        ├── adr/                               # ADR-0001 to ADR-0011 and README.md
        └── contracts/                         # Schemas, examples, ffi/ contract specs
```

## Ownership Boundaries
- **`:app/`** → Frontend Engineer (guided by UI/UX Design Engineer); implemented by Claude Fable in M5.
- **`emulator-core/src/main/rust/`, `emulator-core/src/main/cpp/bridges/` & `emulator-core/src/main/cpp/host/`** → Backend Engineer (with Data & AI Engineer co-owning `telemetry_ring` and `app/src/main/assets/profiles/`); implemented by Claude Fable in M0–M4, M6.
- **`docker/`, `scripts/ci/`, `gradle/`, `rust-toolchain.toml`** → DevOps Engineer; scaffolded in M0 and finalized in Phase 4.
- **`contracts/` & `docs/architecture/`** → Principal Systems Architect; any contract change requires an `arch/contract-<slug>` branch before implementation.
