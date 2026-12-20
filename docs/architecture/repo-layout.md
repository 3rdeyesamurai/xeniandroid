# Monorepo Layout: Xenia Fold 7 APK

This document defines the canonical repository tree to be scaffolded in **M0** (`fable/m0-scaffold`). All paths referenced in `AGENTS.md`, `work-breakdown.md`, and CI scripts map directly to this tree.

```text
xenia-fold7-apk/
├── AGENTS.md                                  # Strict implementation & CI rules (copied from architecture/AGENTS.md)
├── README.md                                  # Build-from-source guide, neutral legal disclaimer, compatibility summary
├── LICENSE                                    # Project license (BSD-3 compatible with Xenia)
├── THIRD_PARTY_NOTICES.md                     # Xenia (BSD-3), Mesa Turnip (MIT), libadrenotools, Oboe, Rust crates
├── settings.gradle.kts                        # Includes :app and :emulator-core
├── build.gradle.kts                           # Root Gradle config (pinned AGP, Kotlin, Compose)
├── gradle.properties                          # Reproducible Gradle flags, arm64-v8a ABI filter
├── gradle/
│   ├── libs.versions.toml                     # Version catalog (AGP, Kotlin, Compose, WindowManager, JUnit)
│   └── wrapper/
│       └── gradle-wrapper.properties          # Pinned Gradle version + SHA-256
├── rust-toolchain.toml                        # Pinned Rust 1.94.1 (LLVM 21.1.8) + clippy/rustfmt/llvm-tools + aarch64-linux-android
│
├── app/                                       # Layer 6 — :app (Kotlin / Jetpack Compose Android Shell)
│   ├── build.gradle.kts                       # arm64-v8a only, useLegacyPackaging = true, zero INTERNET check
│   └── src/
│       ├── main/
│       │   ├── AndroidManifest.xml            # No INTERNET, no MANAGE_EXTERNAL_STORAGE
│       │   ├── assets/
│       │   │   ├── drivers/
│       │   │   │   ├── driver-manifest.json   # Canonical live manifest (schema 1.0.0): entry_library vulkan.ad08xx.so, strict 64-hex zip_sha256, sha256_status "pinned", upstream_provenance; validated by contracts/driver-manifest.schema.json
│       │   │   │   └── turnip-a8xx-pinned.zip # Pinned SHA-256-verified Turnip A8xx build (>= 901c006e, MRs 39874/44838/46551)
│       │   │   └── profiles/
│       │   │       ├── xenia-canary.config.toml
│       │   │       └── games/                 # Per-Title-ID overrides (544307D5.toml, 4D5307F1.toml, ...)
│       │   └── kotlin/com/xenia/fold7/
│       │       ├── MainActivity.kt            # Lifecycle, WindowManager posture collector, SAF picker
│       │       ├── nativebridge/              # Thin Kotlin JNI declarations matching Layer 5
│       │       ├── library/                   # SAF Game Library screen & scanner ViewModel
│       │       ├── drivers/                   # Driver Manager UI (SHA-256 status, ZIP import, TU_DEBUG=sysmem toggle, rollback)
│       │       ├── emulation/                 # SurfaceView host, Flex split layout, HUD overlay
│       │       ├── thermal/                   # Thermal Mode toggle & Samsung bypass-charging guide
│       │       ├── input/                     # Controller mapping & Flex on-screen controls
│       │       ├── settings/                  # Config editor, cache budget/clear, diagnostic export, notices
│       │       └── ui/theme/                  # Material 3 theme & WCAG AA design tokens
│       └── test/                              # JVM unit tests (config precedence, posture state, driver manifest)
│
├── emulator-core/                             # Layers 2–5 — :emulator-core Android Library Module
│   ├── build.gradle.kts                       # NDK r29, CMake + cargo-ndk task wiring, 16 KiB flags
│   └── src/main/
│       ├── cpp/                               # Layer 5 & Layer 3 — Thin C++ bridges (< 200 LOC EACH)
│       │   ├── CMakeLists.txt                 # Links xenia-edge core static libs + libxenia_android_runtime.a, VK_NO_PROTOTYPES=1
│       │   ├── cmake/
│       │   │   └── android-ndk.cmake          # Patch P10: NDK r29 arm64-v8a toolchain wiring, skip xenia-app/wx
│       │   ├── bridges/
│       │   │   ├── lifecycle_jni.cpp          # < 200 LOC
│       │   │   ├── surface_jni.cpp            # < 200 LOC
│       │   │   ├── saf_fd_jni.cpp             # < 200 LOC
│       │   │   ├── input_ndk_bridge.cpp       # < 200 LOC
│       │   │   ├── xenia_memory_bridge.cpp    # < 200 LOC (connects Xenia Memory -> page_size/writewatch/exception_bridge)
│       │   │   ├── xenia_vulkan_bridge.cpp    # < 200 LOC (connects Xenia Vulkan CP -> turnip_loader/pipeline_cache_store)
│       │   │   ├── xenia_audio_bridge.cpp     # < 200 LOC (Patch P8: AudioDriver -> audio_pipeline SPSC ring)
│       │   │   └── xenia_telemetry_bridge.cpp # < 200 LOC (batched frame metrics -> telemetry_ring/adpf_governor)
│       │   └── include/
│       │       └── xenia_android_ffi.h        # Generated/verified C ABI header matching contracts/ffi/
│       │
│       └── rust/                              # Layer 4 — Single Cargo Workspace (12 Crates)
│           ├── Cargo.toml                     # Workspace manifest + release-cross-lto & release-fat-fallback profiles
│           ├── Cargo.lock                     # Pinned dependencies (audited via cargo-audit)
│           ├── .cargo/config.toml             # arm64-v8a RUSTFLAGS (+crc,+dotprod,+fp16,+lse,-sve,-sve2, 16 KiB)
│           └── crates/
│               ├── xenia-android-runtime/     # Crate 1: Top-level cxx/C FFI facade, lifecycle, error codes
│               ├── adpf_governor/             # Crate 2: Closed-loop ADPF + 1 Hz AThermal two-tier ladder
│               ├── audio_pipeline/            # Crate 3: AAudio/Oboe Exclusive + 16000/3 us XMA2 SPSC ring
│               ├── saf_vfs/                   # Crate 4: SAF FD -> pread + memfd wrappers
│               ├── turnip_loader/             # Crate 5: SHA-256 ZIP verify, Zip-Slip guard, adrenotools, TU_DEBUG=sysmem
│               ├── page_size/                 # Crate 6: sysconf(_SC_PAGESIZE), 16 KiB alignment, 4.5 GiB & W^X JIT memfd
│               ├── exception_bridge/          # Crate 7: Async-signal-safe SIGSEGV wrapper (delegates ESR to upstream)
│               ├── writewatch_tracker/        # Crate 8: Lock-free dirty-page bitmap (LSE atomics + NEON ctz coalescer)
│               ├── pipeline_cache_store/      # Crate 9: Adaptive 4 GiB LRU VkPipelineCache/SPIR-V store (mmap/xxh3/zstd)
│               ├── xex_iso_reader/            # Crate 10: Zero-copy pread + read-ahead prefetch ring (ISO/GOD/XEX)
│               ├── input_mapper/              # Crate 11: Native AInputEvent merger, deadzone curves, haptics
│               └── telemetry_ring/            # Crate 12: Lock-free cache-line-aligned ring buffer + CSV/JSON export
│
├── third_party/                               # Pinned external C/C++ submodules / vendored trees
│   ├── xenia/                                 # has207/xenia-edge @ 8f8d7a3c70a388715e58161fdddbc98f921d0b8a (fork/submodule)
│   ├── patches/xenia/                         # Numbered patch queue (P1-P10 from UPSTREAM-AUDIT.md)
│   ├── libadrenotools/                        # Vendored bylaws/libadrenotools @ 8fae8ce (+ liblinkernsbypass @ aa39758)
│   └── oboe/                                  # Pinned Google Oboe submodule for Exclusive LowLatency AAudio
│
├── contracts/                                 # Machine-validated schemas & FFI contract specs (copied from Phase 1)
│   ├── telemetry_ring.schema.json
│   ├── config.schema.json
│   └── driver-manifest.schema.json
│
├── scripts/
│   ├── ci/
│   │   ├── ci-local.sh                        # Single-command local gate runner (GATE-C1..C11)
│   │   ├── apk_audit.py                       # Unified DevOps-verified binary audit (CHECKS=C4,C5,C6,APK)
│   │   ├── check-elf-16kb.sh                  # Thin wrapper -> CHECKS=C4,APK apk_audit.py (GATE-C4)
│   │   ├── check-zero-sve.sh                  # Thin wrapper -> CHECKS=C5 apk_audit.py (GATE-C5)
│   │   ├── check-no-libvulkan.sh              # Thin wrapper -> CHECKS=C6 apk_audit.py (GATE-C6)
│   │   ├── check-bridge-loc.sh                # GATE-C7: every emulator-core/src/main/cpp/bridges/*.cpp < 200 LOC
│   │   ├── check-unsafe-safety.sh             # GATE-C8: every unsafe block has // SAFETY: + deny attribute
│   │   ├── check-no-audiotrack.sh             # GATE-C9: APK dex/smali scan for AudioTrack == 0
│   │   ├── check-no-internet-perm.sh          # NFR-14: merged AndroidManifest.xml excludes INTERNET & MANAGE_EXTERNAL_STORAGE
│   │   ├── check-no-4kb-hardcode.sh           # EC-2: grep gate for 4096/0x1000 outside allowlisted emitter constant
│   │   ├── repro_check.sh                     # GATE-C10: double-build unsigned APK SHA-256 identity check
│   │   └── apk_diff.py                        # Explains any entry/CRC/mtime diff between two unsigned APKs
│   └── pgo/
│       └── ingest-profdata.sh                 # Merges user-supplied .profraw traces via llvm-profdata for PGO builds
│
├── docker/
│   └── Dockerfile.build                       # Reproducible build container (NDK r29, JDK, Rust, cargo-ndk, CMake, Ninja)
│
└── docs/
    └── architecture/                          # Living copy of Phase 1 architecture package + future ADRs
```

## Ownership Boundaries
- **`:app/`** → Frontend Engineer (guided by UI/UX Design Engineer); implemented by Claude Fable in M5.
- **`emulator-core/src/main/rust/` & `emulator-core/src/main/cpp/bridges/`** → Backend Engineer (with Data & AI Engineer co-owning `telemetry_ring` and `app/src/main/assets/profiles/`); implemented by Claude Fable in M0–M4, M6.
- **`docker/`, `scripts/ci/`, `gradle/`, `rust-toolchain.toml`** → DevOps Engineer; scaffolded in M0 and finalized in Phase 4.
- **`contracts/` & `docs/architecture/`** → Principal Systems Architect; any contract change requires an `arch/contract-<slug>` branch before implementation.
