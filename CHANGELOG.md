# Changelog

All notable changes to Xenia Fold 7 APK are documented in this file. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses [Semantic Versioning](https://semver.org/) pre-release tags.

Milestone labels below (M0-M4) follow the implementation branches and commit scopes. `docs/architecture/work-breakdown.md` plans the same work under slightly different numbers (for example, it schedules the Turnip loader as M3, while the commit that landed it is scoped `m2`).

## [0.1.0-rc1] - 2026-12-20

First release candidate. **Verified on a Linux host only; nothing has been run on a physical Galaxy Z Fold 7.** See [Known limitations](#known-limitations-and-v01-scope-notes) and the Verified/Unverified table in [`README.md`](README.md).

Source: `main` @ `67fa0df041d9a5ddc3ef844ec68515f7aa7473e7` (fast-forwarded from `rc/v0.1-integration` at Gate 3).

### Added

#### M0: Foundation, toolchain, scaffold, data tooling
- Pinned native toolchain provisioning under `/workspace/toolchains/`, `Dockerfile`, `docker/Dockerfile.build`, `rust-toolchain.toml` and the local gate runner `scripts/ci/ci-local.sh` with its audit scripts (`apk_audit.py`, `repro_check.sh`, `apk_diff.py`, the `check-*.sh` gates) (`0eccdfa`).
- NDK r29 `arm64-v8a` compile spike of `has207/xenia-edge @ 8f8d7a3c`: **PASS** (`docs/spikes/m0.1-compile-spike.md`).
- Two-module Gradle project (`:app`, `:emulator-core`), CMake JNI bridge and the 12-crate Rust workspace (`a7949fe`).
- Host telemetry tooling: `telemetry_ring` binary parser, schema validator, benchmark reporter and synthetic fixtures; Fold 7 global/per-game config pack with schema and invariant validator; Rust/C++ PGO ingest pipeline (`d5fd70b`, `a60735b`, `d5baf5c`, `71f628d`).
- Compose shell and design system: Gradle `:app` scaffold (AGP 9.5.3, Gradle 9.9.4, `minSdk 35` / `compileSdk 36`), swappable Material 3 tokens with WCAG contrast tests, dark-only theme, canonical navigation (Library, Drivers, Thermal, Controller, Play), SAF game library, Driver Manager state, Thermal Mode and bypass-charging guidance, controller mapper, telemetry HUD, merged-manifest permission gate and static policy tests, posture mapping with a synthesised 32 dp hinge safe band and `WindowSizeClass` layout (`d6d5aee` through `8c858a8`).

#### M1: Rust runtime and thin C++ bridges
- Core runtime crates: `page_size`, `adpf_governor`, `audio_pipeline`, `saf_vfs`, `xex_iso_reader`, `input_mapper`, `telemetry_ring`, `writewatch_tracker`, `pipeline_cache_store`, `exception_bridge` and the `xenia-android-runtime` facade (`b13e9ce`).
- Thin C++ JNI/NDK bridges (each under 200 lines), the C ABI header `xenia_android_ffi.h` and the `NativeRuntime` Kotlin bindings (`ec1e081`).

#### M2: Turnip A8xx loader and driver distribution
- Pure-Rust `turnip_loader` crate (SHA-256, in-tree inflate, ZIP and ELF64 validation, driver registry, rollback) and the bundled, hash-pinned Turnip A8xx driver (`72d5383`).
- Canonical `driver-manifest.json` for the bundled driver `turnip-a8xx-v26.0.0-rc08` (SHA-256 `27e400a39cae06ac22695d74b837449868f712c679662c5793776bd575eca3bd`, entry library `vulkan.ad08xx.so`); the app hashes the packaged ZIP, imports it with the pin as the expected SHA-256, and only then lists it as Verified (`6a1fdcc`).

#### M3: Remaining bridges and input
- `InputConfigBridge` FFI/JNI and the C++ bridges `aaudio_bridge.cpp`, `adpf_ndk_bridge.cpp`, `vulkan_loader_bridge.cpp` and `driver_jni.cpp` (`73bc50d`). The bridge set is now 10 files, none over 200 lines (largest: 111).

#### M4: Xenia patch queue and app integration
- Upstream Xenia patch queue **P1-P9** authored and verified against `8f8d7a3c` (`ec54f42`); P10 (NDK build wiring) comes from the M0 scaffold. All 10 patches apply cleanly, individually and cumulatively.
- Injectable `NativeRuntimeApi` with real JNI bridge adapters (SAF VFS, runtime, drivers, telemetry, input config, input events), an `UnlinkedNativeRuntimeApi` for JVM-safe tests (`e15ea9a`).
- App starts the native runtime, attaches the game `Surface`, routes gamepad input and shows diagnostics (`729eace`).
- HUD parser for the real `xe_tel_snapshot_hud` document with an honest data-source label: measured data is shown as on-device only on a physical device with real frames; emulators and the mock stream are labelled **SIMULATED DATA** (`d8f66ef`).

### Security and correctness: Phase 3 adversarial audit closures

The independent Code Review, QA and AppSec passes of Phase 3 found 1 Blocker and 6 Majors (plus minors). All are closed at `67fa0df` except where noted; closure was re-verified by all three reviewers.

| ID | Severity | What was wrong | Fix (commit) |
|---|---|---|---|
| `CR-B1` | Blocker | `exception_bridge` used a hand-rolled `struct SigAction` with the wrong field order for Android Bionic LP64, so the first `SIGSEGV`/`SIGBUS` would have jumped to `0x08000004` | `BionicLp64SigAction` (32 B, `sa_flags@0`, `sa_sigaction@8`, `sa_mask@16`, `sa_restorer@24`) and `GlibcLp64SigAction` (152 B) with compile-time `size_of`/`offset_of` assertions and a layout test; `AltStackGuard` calls `sigaltstack(SS_DISABLE)` on thread teardown (`CR-m3`) (`079079f`) |
| `CR-M1` | Major | Data race in `TelemetryRing::latest_slot()`; unsynchronized same-role callers on the SPSC queues of `telemetry_ring`, `audio_pipeline`, `pipeline_cache_store` | Atomic seqlock for `latest_slot()`; producer/consumer serialization on each queue; new Miri concurrency tests (`079079f`) |
| `CR-M2` | Major | `RwLock` taken inside the real-time AAudio callback `xe_audio_render_stereo_f32` | Lock-free `AUDIO_ENGINE_PTR` (`AtomicPtr`) with an `AUDIO_ACTIVE_READERS` quiescent drain; `ring_capacity_frames` capped at `MAX_RING_CAPACITY_FRAMES` (`079079f`) |
| `CR-M3` | Major | `is_safe_driver_id("..")` let a driver ID escape the extract root and reach `remove_dir_all` | Rejects `.`, `..`, leading/trailing dots, `..` substrings and separators; destination must be a direct child of the extract root (`707958a`) |
| `CR-M4` | Major | `xe_driver_import_zip_fd` read the whole file unbounded and leaked the fd on early errors | Fd wrapped in `OwnedFd` on entry; read bounded with `Read::take(64 MiB + 1)` (`707958a`) |
| `CR-M5` | Major | `writewatch_tracker` dropped dirty pages past `out_ranges` capacity and could free a handle still in use | `drain_ranges` restores un-emitted bits; `active_readers` quiescent reclamation before free in `xe_ww_destroy` (`079079f`) |
| `CR-M6` | Major | Patch P4 `FlushCodeRange` computed the RX alias without bounds checks | Overflow-safe bounds checks for both write and execute views in `p04-a64-flush-code-range-rx-alias.patch` (`ee22215`) |
| `AS-1` | High | Plain `dlopen()` of an extracted Turnip `.so` from `app_data_file` is blocked by Android 15/16 SELinux and linker namespaces | Load via sealed `memfd` + `android_dlopen_ext` with a `sphal`-parented namespace (`707958a`). **Partial:** two optional hardening notes remain (below) |
| `AS-2` | High | ZIP ingestion lacked CRC-32 and complete ELF checks, and allowed duplicate members | Duplicate-member rejection, in-memory CRC-32 and full `Elf64_Ehdr`/`Elf64_Phdr` checks before any write; `0o700` staging, `O_NOFOLLOW`, `0o500` `.so`, atomic rename (`707958a`) |
| `AS-3` | High | `pipeline_cache_store` trusted an unauthenticated header and could allocate up to 4 GiB | `envelope_checksum64` covers the 20-byte header and payload; blobs capped at `MAX_BLOB_BYTES` (64 MiB) before read/allocation (`079079f`) |
| `AS-4` | Medium | Manifest allowed a pending-pin bypass and a mismatched entry library | Pinned-only manifest (`vulkan.ad08xx.so`, `upstream_provenance`); pending-pin handling removed from native and Kotlin (`707958a`, `67fa0df`) |
| `AS-5` | Medium | `prefetch_bytes` unbounded before `next_power_of_two()` | Clamped to 64 MiB in `xex_iso_reader`; `xe_reader_open` rejects larger values (`707958a`) |
| `QA M-1` | Major | Schema/Kotlin/manifest `entry_library` disagreed with the real ZIP (`vulkan.ad08xx.so`) | Schema, manifest and Kotlin parser aligned; strict 64-hex `zip_sha256`, `sha256_status: "pinned"` (`707958a`, `67fa0df`) |
| `QA M-3` | Major | Native driver registry lived only in memory and was lost on process restart | Atomic persistence to `<extract_root>/.driver-registry.json` (temp file, `sync_all`, rename), validated on load (`707958a`) |
| `QA m-5` | Minor | GATE-C3 Miri covered 4 of the 6 lock-free crates | `scripts/ci/ci-local.sh` now runs all 6 (`ee22215`) |
| `QA m-3` | Minor | Docs still referred to `bundled-turnip-a8xx.manifest.json` and the pending-pin sentinel | **Resolved in this release's docs commit:** `repo-layout.md`, ADR-0004, `contracts/README.md` and the example manifest now match the live `driver-manifest.json` |

Minors closed in the same series: `CR-m1` (surface window release ordering), `CR-m2` (Vulkan handle swap under a mutex, balanced `dlclose`, no `dlclose` of the injected loader in `~VulkanInstance` on Android), `CR-m3`, `CR-m4` (JSON control-character escaping, `OutOfMemory` with retry in `driver_jni.cpp`), `CR-m5` (stale `onSurface` callback), `CR-m7` (CRC-32 and full ELF check; `setenv`/`unsetenv` removed), and the two Kotlin unit-test compiler warnings (`QA m-6`, partially).

### Changed
- `DriverManifestParser` accepts only `vulkan.ad08xx.so` and `libvulkan_freedreno.so`, requires `sha256_status == "pinned"` and a strict 64-char lowercase-hex `zip_sha256`, and understands `upstream_provenance`. A claimed known-good driver with a different digest is **Mismatch** (blocked).
- `TU_DEBUG=sysmem` is recorded as an atomic flag instead of calling `setenv`/`unsetenv` from a multithreaded process.
- Documentation: README rewritten for this release; Turnip manifest references in `docs/architecture/` (`repo-layout.md`, `contracts/README.md`, `contracts/ffi/README.md`, `system-design.md`, `toolchain-matrix.md`, ADR-0004) and `third_party/README.md` updated to match the shipped manifest; ADR-0004 gains an Implementation Amendment.

### Removed
- `bundled-turnip-a8xx.manifest.json` as a runtime asset, the `PENDING_M0_ARTIFACT_PIN` pending-pin path in the parser, verifier and view-model, and the Driver Manager "pin pending" banner. The sentinel is kept only in negative tests that prove it is rejected.

### Verification

Counts below are those recorded at `67fa0df` by QA's re-verification, with the three that can be re-run quickly independently re-run on the Gate 4 docs branch (same code) on 2026-12-20.

| Check | Result |
|---|---|
| `ci-local.sh --strict` | **13/13 PASS**, 0 SKIP, 0 FAIL |
| `ci-local.sh --repro` | PASS: two clean builds, byte-identical unsigned release APK `9fed2ac842f70a89e6c2ad237a415033adb9ecd8a62a0a57c75968e28c7a2e60` |
| Rust host tests (`cargo test --workspace --locked`) | **51/51** (re-run on this branch: 51/51) |
| Miri (6 lock-free crates) | **25/25** (re-run on this branch: 25/25) |
| Android JVM unit tests (`:app:testDebugUnitTest`) | **263/263** (29 suites); `lintDebug` 0 errors, 12 warnings |
| Python (`pytest`) | **40/40** (re-run on this branch: 40/40); `ruff` and `mypy --strict` clean |
| Xenia patches P1-P10 vs `8f8d7a3c` | **10/10** apply cleanly, individually and cumulatively |

Reviewer verdicts at `67fa0df`: Code Review **APPROVE WITH NOTES**, QA **PASS WITH NOTES**, AppSec re-verification: 13 closed, 1 partial (`AS-1`), 0 open.

### Known limitations and v0.1 scope notes

- **`M-2`: Xenia C++ core is not linked yet.** `libxenia_android_core.so` is the v0.1 control plane. `xe_rt_launch_title` records the title URI and ignores the override TOML; no guest code executes. Linking the patched `xenia-edge` (P1-P10) is the M4 integration deliverable.
- **Compact 6-field HUD snapshot (`M-4`).** `xe_tel_snapshot_hud` emits only `frame_index`, `fps`, `frame_time_us`, `thermal_tier`, `adpf_target_fps` and `dropped_records`. The HUD shows `n/a` for percentiles, thermal headroom, shader stalls, cache hit rate and audio underruns instead of inventing values. A dedicated schema, or an expanded snapshot, is post-v0.1.
- **Two optional `AS-1` hardening notes** (recommended before the first device sideload; non-blocking):
  1. `turnip_loader` ignores the return value of `fcntl(F_ADD_SEALS)` in `dlopen_turnip_library_with_dir`; it should fail closed with `DriverError::LoadFailed`.
  2. The `sphal` namespace search and permitted paths include the writable `so_path.parent()` (an `app_data_file` directory); restrict them to `/vendor/lib64:/system/lib64` (plus `native_lib_dir` if required) and cache the namespace handle instead of creating one per call.
- **Device-only items.** Everything in the README's Unverified on Device column stays open until sideload, including Turnip load under Android 16 SELinux and the `TU_DEBUG=sysmem` effect on Mesa.
- **Other open, non-blocking review items:** AAudio/ADPF query JNI wrappers (`QA m-1`); player-0-only input mapping with one merged stick deadzone (`QA m-2`); `xenia_android_ffi.h` is 242 lines, outside `bridges/` (`QA m-4`); 12 non-fatal `lintDebug` warnings (`QA m-6`); Patch P5 `x18` guard is comment-only and P8 CMake/factory wiring is M4 scope (`CR-m6`); `pipeline_cache_store` C declarations missing from the FFI header (`CR-N2`); registry file read is not size-capped (AppSec note).
- No `LICENSE` or `THIRD_PARTY_NOTICES.md` is committed yet.
