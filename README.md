# Xenia Fold 7 APK

An Android (Kotlin / Jetpack Compose) front end, a Rust runtime and a thin C++ NDK bridge layer, built to run a patched [`has207/xenia-edge`](https://github.com/has207/xenia-edge) Xbox 360 emulator core on one device: the **Samsung Galaxy Z Fold 7**.

> **Release status: `v0.1.0-rc1` (2026-12-20). Host-verified, not yet device-verified.**
> Everything in this repository has been built and tested on a Linux host. **Nothing has been run on a physical Galaxy Z Fold 7 yet** (see [Verified on Host vs. Unverified on Device](#verified-on-host-vs-unverified-on-device-pending-sideload)).
> The Xenia C++ core is **not yet linked** into `libxenia_android_core.so` in this release (QA `M-2`, scheduled for M4 integration). The v0.1 APK is the control plane: shell UI, driver manager, runtime, telemetry and the P1-P10 patch queue. It does **not** execute Xbox 360 guest code yet.

This project ships no games, BIOS/NAND dumps, keys or copyrighted art (`NG-2`). Every test fixture is synthetic.

---

## Contents

1. [Target hardware and runtime constraints](#target-hardware-and-runtime-constraints)
2. [Architecture (6 layers)](#architecture-6-layers)
3. [Build, test and reproducibility](#build-test-and-reproducibility)
4. [Turnip A8xx Driver Manager and user ZIP import](#turnip-a8xx-driver-manager-and-user-zip-import)
5. [Verified on Host vs. Unverified on Device (Pending Sideload)](#verified-on-host-vs-unverified-on-device-pending-sideload)
6. [Per-game profiles](#per-game-profiles)
7. [Repository map and further reading](#repository-map-and-further-reading)

---

## Target hardware and runtime constraints

| Item | Value |
|---|---|
| Device | Samsung Galaxy Z Fold 7 (cover display, unfolded flat, half-opened Flex posture) |
| SoC / CPU | Snapdragon 8 Elite (Oryon Gen 2). **No SVE/SVE2/SME**: all shipped code is built with `-sve,-sve2` and audited for zero such instructions (`GATE-C5`) |
| GPU | Adreno 830, driven by a Mesa **Turnip A8xx** Vulkan driver loaded at runtime. The APK never links `libvulkan.so` (`GATE-C6`, `NG-5`) |
| ABI | `arm64-v8a` only |
| Android | `minSdk 35`, `compileSdk 36`, `targetSdk 36` (Android 15/16) |
| Page size | **16 KiB**. Every ELF `PT_LOAD` is aligned to `0x4000`, the APK is `zipalign -P 16`, and no host allocation hardcodes 4 KiB (`page_size::host_page_size()`, `GATE-C4`, `EC-2`) |
| Memory model | Strict W^X (`EC-3`): no `PROT_READ|PROT_WRITE|PROT_EXEC` mapping. Guest RAM is one sparse 4.5 GiB `memfd` (Patch P2); JIT uses dual-mapped RW/RX `memfd` aliases (Patches P3, P4) |
| Audio | Native AAudio only; zero `android.media.AudioTrack` (`GATE-C9`, Patch P8) |
| Permissions | Zero `INTERNET`, zero `MANAGE_EXTERNAL_STORAGE` (`NFR-14`); games are opened through the Storage Access Framework |
| Toolchain | NDK r29 (`29.0.14206865`, Clang 21), Rust 1.94.1 (LLVM 21.1.8) + cargo-ndk 4.1.2, AGP 9.5.3, Gradle 9.9.4, Temurin JDK 21, Miri `nightly-2026-12-16`; pins in `scripts/ci/toolchain-pins.env`, installed under `/workspace/toolchains/` |
| Upstream | `has207/xenia-edge @ 8f8d7a3c70a388715e58161fdddbc98f921d0b8a` plus patches `p01`-`p10` in `third_party/patches/xenia/` (all 10 apply cleanly to the pinned commit) |

---

## Architecture (6 layers)

```text
Layer 6  Android shell        :app            Kotlin / Jetpack Compose (Fold 7 UI)
Layer 5  JNI / NDK bridges    emulator-core   10 C++ files, each < 200 lines
Layer 4  Rust runtime         emulator-core   12 crates, zero external dependencies
Layer 3  FFI boundary         xenia_android_ffi.h  (extern "C" / #[repr(C)])
Layer 2  Xenia core           third_party     has207/xenia-edge + patch queue P1-P10  (not linked in v0.1.0-rc1)
Layer 1  Android OS / HAL     SAF, AAudio, ADPF/AThermal, memfd, Turnip Vulkan ICD, input
```

Full diagram: [`docs/architecture/system-design.md`](docs/architecture/system-design.md).

### Layer 4: 12 zero-dependency Rust crates

`emulator-core/src/main/rust/` is one Cargo workspace. `Cargo.lock` lists exactly these 12 workspace crates and no external crate. `xenia-android-runtime` is the facade that builds the `staticlib` linked into `libxenia_android_core.so`.

| Crate | Role |
|---|---|
| `xenia-android-runtime` | C ABI facade, lifecycle, status codes, driver-import FFI (`xe_driver_import_zip_fd`) |
| `page_size` | Host page size, alignment helpers, guest-arena and JIT `memfd` backing |
| `exception_bridge` | Async-signal-safe `SIGSEGV`/`SIGBUS` trampoline with `sigaltstack`; Bionic LP64 `sigaction` layout |
| `writewatch_tracker` | Lock-free dirty-page bitmap and range coalescer (`xe_ww_*`) |
| `audio_pipeline` | AAudio render path and SPSC ring (`xe_audio_render_stereo_f32` is lock-free) |
| `saf_vfs` | Detached SAF file descriptors, `pread` access |
| `xex_iso_reader` | XEX/ISO/GOD title probing and read-ahead reader |
| `input_mapper` | Gamepad event merging, deadzones, remapping (`#![forbid(unsafe_code)]`) |
| `adpf_governor` | ADPF hint loop and thermal ladder (`#![forbid(unsafe_code)]`) |
| `telemetry_ring` | Cache-line-aligned telemetry ring, latest-slot seqlock, JSON/CSV export |
| `pipeline_cache_store` | Authenticated on-disk Vulkan pipeline-cache store with async flush queue |
| `turnip_loader` | Driver manager: SHA-256, ZIP/ELF validation, atomic extraction, registry, sealed-`memfd` + `sphal` loading |

### Layer 5: 10 thin C++ NDK bridges

`emulator-core/src/main/cpp/bridges/`. `GATE-C7` (`scripts/ci/check-bridge-loc.sh`) requires every file to be under 200 lines. The shared header `include/xenia_android_ffi.h` (242 lines) is outside `bridges/` and is a tracked QA note (`m-4`).

| File | Lines | Role |
|---|---:|---|
| `lifecycle_jni.cpp` | 90 | Runtime lifecycle and title launch JNI (`xe_rt_*`) |
| `surface_jni.cpp` | 38 | `ANativeWindow` hand-off for the game surface |
| `saf_fd_jni.cpp` | 46 | SAF file-descriptor hand-off |
| `input_ndk_bridge.cpp` | 51 | `AInputEvent` forwarding to `input_mapper` |
| `xenia_memory_bridge.cpp` | 53 | Guest-arena `memfd`, W^X JIT mapping, thread `sigaltstack` and fault-trampoline install |
| `xenia_telemetry_bridge.cpp` | 44 | Telemetry snapshot (`xe_tel_snapshot_hud`) and export |
| `aaudio_bridge.cpp` | 111 | AAudio stream and real-time callback into `audio_pipeline` |
| `adpf_ndk_bridge.cpp` | 107 | `APerformanceHint` / `AThermal` access |
| `vulkan_loader_bridge.cpp` | 55 | Opens the Turnip ICD via `turnip_loader`, exposes `vkGetInstanceProcAddr` for Patch P1 |
| `driver_jni.cpp` | 98 | Driver list/import/select/delete JNI |

### Layer 6: Compose Fold 7 UI

`app/src/main/kotlin/com/xenia/fold7/`. The shell has five destinations in this order: **Library, Drivers, Thermal, Controller, Play** (`ui/AppDestination.kt`). The theme is dark-only with WCAG-checked design tokens (`ui/theme/`).

| Package | Responsibility |
|---|---|
| `library/` | SAF tree picker, title scanner, detached-fd hand-off |
| `drivers/` | Driver Manager: manifest parser, SHA-256 verifier, badges, registry, import/rollback/delete UI |
| `fold/` | Posture mapping (Cover / Flat / Flex) from Jetpack WindowManager, a synthesised 32 dp hinge safe band, game/controls layout planner, pre-rotation transform |
| `emulation/` | Game `SurfaceView` host (`EmulationScreen.kt`) |
| `telemetry/` | HUD overlay and native snapshot parser with a mandatory data-source badge |
| `thermal/` | Thermal Mode and bypass-charging guidance |
| `input/` | Controller mapping UI and gamepad event routing |
| `nativebridge/` | Kotlin side of the JNI contract, real and fake bridges (`NativeRuntimeApi`, `RealNativeBridges`) |

---

## Build, test and reproducibility

All commands run from the repository root. The pinned toolchain lives in `/workspace/toolchains/`.

```bash
source /workspace/toolchains/env.sh

# Full local gate runner. All 13 gates must pass; --strict turns any SKIP into a failure.
./scripts/ci/ci-local.sh --strict

# Reproducibility gate (GATE-C10): two clean builds, byte-identical unsigned release APK.
./scripts/ci/ci-local.sh --strict --repro
```

`ci-local.sh --list` prints the gate table. The 13 gates in a `--strict` run are `TOOL` (toolchain pins), `C1` (Gradle `assembleDebug`), `C2a/C2b/C2c` (`cargo fmt`, `clippy -D warnings`, `cargo test`), `C3` (Miri), `C4-6` (16 KiB ELF, zero SVE, zero `libvulkan` `DT_NEEDED`), `C7` (bridge LOC), `C8` (`unsafe` policy and `// SAFETY:`), `EC-2` (no hardcoded 4 KiB), `C9` (no `AudioTrack`), `N14` (no `INTERNET` / `MANAGE_EXTERNAL_STORAGE`) and `C11` (`cargo-audit` and `gitleaks`).

### Targeted commands

```bash
source /workspace/toolchains/env.sh

# Rust host tests (12 crates)
cargo test --manifest-path emulator-core/src/main/rust/Cargo.toml --workspace --locked

# Miri on the 6 lock-free crates (what GATE-C3 runs)
for c in audio_pipeline telemetry_ring writewatch_tracker pipeline_cache_store input_mapper exception_bridge; do
  cargo +"$XENIA_MIRI_TOOLCHAIN" miri test --manifest-path emulator-core/src/main/rust/Cargo.toml -p "$c"
done

# Android (JVM unit tests, lint, debug APK)
./gradlew --no-daemon :app:check :app:lintDebug :app:testDebugUnitTest
./gradlew --no-daemon :app:assembleDebug

# Data pipeline (Python): tests, plus config and telemetry validators
cd tools/data-pipeline
uv run --no-sync pytest -v
uv run --no-sync xenia-config validate-pack ../../app/src/main/assets/profiles
uv run --no-sync xenia-telemetry validate fixtures/*.json
cd ../..

# Audit an already-built APK (16 KiB ELF, SVE, libvulkan, AudioTrack, permissions)
./scripts/ci/ci-local.sh --audit app/build/outputs/apk/release/app-release-unsigned.apk
```

Release builds default to the `release-fat-fallback` Cargo profile (fat LTO). Pass `-PxeniaReleaseProfile=cross-lto` for Cross-Language ThinLTO (`gradle.properties`, ADR-0006). Reproducible builds use `-ffile-prefix-map` / `--remap-path-prefix` and `SOURCE_DATE_EPOCH`; the QA-recorded run at `67fa0df` produced the same unsigned release APK in both clean builds (SHA-256 `9fed2ac842f70a89e6c2ad237a415033adb9ecd8a62a0a57c75968e28c7a2e60`).

---

## Turnip A8xx Driver Manager and user ZIP import

Open **Drivers** in the app (screen title "Driver manager"). Rules, enforced by `turnip_loader` (Rust) and mirrored in the Kotlin Driver Manager:

### The bundled driver and its manifest

`app/src/main/assets/drivers/driver-manifest.json` (schema `contracts/driver-manifest.schema.json`) declares the known-good drivers. The shipped entry is:

| Field | Value |
|---|---|
| `driver_id` | `turnip-a8xx-v26.0.0-rc08` (Vulkan 1.4.335, Adreno 830) |
| `bundled_asset_path` | `drivers/turnip-a8xx-pinned.zip` |
| `entry_library` | `vulkan.ad08xx.so` (the schema also accepts `libvulkan_freedreno.so`) |
| `zip_sha256` | `27e400a39cae06ac22695d74b837449868f712c679662c5793776bd575eca3bd` (strict 64 lowercase hex) |
| `sha256_status` | `"pinned"` (the only accepted value; no pending-pin sentinel exists) |
| Mesa | commit `>= 901c006e67bd5e467071c3643a95a618215b1020`, MRs 39874, 44838, 46551 |
| `upstream_provenance` | `K11MCH1/AdrenoToolsDrivers`, tag `v26.0.0-rc08`, asset `turnip_a8xx.zip` |
| License | MIT (Mesa 3D Graphics Library) |

An example copy for schema validation is `docs/architecture/contracts/examples/bundled-turnip-a8xx.manifest.json` (identical to the live file).

On first run the app hashes the packaged ZIP, imports it into native code **with the pin as the expected SHA-256**, and only then lists it as **Verified**. If the packaged bytes differ, the driver is listed as **Mismatch** (blocked); a missing asset or native refusal is reported and never shown as Verified.

### Importing your own driver ZIP

1. Tap **Import driver ZIP** and pick a `.zip` with the system file picker (SAF; the app has no `INTERNET` or all-files permission). The optional **Expected SHA-256** field lets you supply a hash to check the file against. The app passes a detached file descriptor to native code; native reads at most 64 MiB (+1 byte to detect overflow).
2. The ZIP must be an AdrenoTools-style package: an arm64 Vulkan ICD shared object (for example `vulkan.ad08xx.so`, or `libvulkan_freedreno.so`) and, optionally, a `meta.json` with `libraryName`, `name` and `driverVersion`. If `meta.json` names a library, that file is used; otherwise `vulkan.ad08xx.so` / `libvulkan_freedreno.so`, otherwise the single `.so` in the archive. Only plain ASCII `.so` base names are accepted.
3. Native validation runs **fully in memory before anything is written to disk**:
   - SHA-256 of the ZIP (compared with the pin when one is supplied; a wrong pin is `Mismatch`).
   - Limits: at most **32** entries and **64 MiB** uncompressed (`MAX_ENTRY_COUNT`, `MAX_UNCOMPRESSED_BYTES`); stored or deflate entries only.
   - Rejected: absolute or `..` paths, control characters, symlinks, **duplicate member names**, local-header/central-directory disagreement.
   - **CRC-32** (IEEE 802.3) of every entry must match.
   - The entry library must be a well-formed **ELF64 little-endian `ET_DYN` `EM_AARCH64`** with the full 64-byte header, a bounds-checked program header table, every `PT_LOAD` aligned to `0x4000` (16 KiB), and a non-executable `PT_GNU_STACK`.
4. Only after validation, files are written into a fresh `0o700` staging directory (`O_NOFOLLOW`, `.so` mode `0o500`) and **atomically renamed** into `filesDir/drivers/<driver_id>/`. A failure at any step leaves no partial driver. Driver IDs are restricted (lowercase alphanumerics, `.`, `_`, `-`, no leading/trailing dot, no `..`, at most 64 characters), and the destination must be a direct child of the extract root. Without an explicit ID, one is derived as `user-turnip-<first 12 hex of SHA-256>`.
5. Status: a ZIP whose hash matches a pinned manifest entry is **Verified**. Anything else you import is **Unverified**: selecting it shows a confirmation dialog first. A package that claims a known-good identity with a different hash, or contradicts a SHA-256 you supplied, is **Mismatch** and is never loaded.
6. The registry (installed drivers, active driver, last known-good) is persisted atomically in `<extract_root>/.driver-registry.json`; entries whose `.so` is missing or whose fields fail validation are dropped on load.

### Loading, fallback and reset

- **Use and test** selects the driver and calls `xe_turnip_open_vulkan`. On Android, native code copies the already validated `.so` into a **sealed anonymous `memfd`** (`F_SEAL_WRITE|SHRINK|GROW|SEAL`) and loads it with `android_dlopen_ext(ANDROID_DLEXT_USE_LIBRARY_FD)` inside a namespace parented to the `sphal` namespace (details and rationale: [`docs/LESSONS-LEARNED-v0.1.md`](docs/LESSONS-LEARNED-v0.1.md)). If the namespaced load is refused, it retries with the sealed `memfd` alone. Host builds use `dlopen(RTLD_LOCAL|RTLD_NOW)`.
- **Fallback:** if a load fails, native resets the active driver to the **last known-good** (last Verified driver that loaded) and the UI shows which driver it rolled back to. It never silently falls back to the system `libvulkan.so`. The **Roll back to last known-good** button does the same on demand.
- **`TU_DEBUG=sysmem`** toggle: for GMEM-related visual glitches. v0.1 records the flag atomically (`apply_tu_debug_env`) rather than calling `setenv`; how it reaches Mesa on hardware is unverified.
- **Delete:** user-imported drivers can be deleted (the bundled driver cannot); if the deleted driver was active, the last known-good becomes active.
- **Bundled driver recovery:** the Driver Manager re-hashes the packaged ZIP and re-imports it into native code each time it starts, so the bundled driver is restored if its extracted copy is missing.

---

## Verified on Host vs. Unverified on Device (Pending Sideload)

Verified results come from QA's re-verification at `67fa0df` (`rc/v0.1-integration`), the Code Review and AppSec re-verification addenda, and a re-run of the Rust, Miri and Python suites on this branch for this release. The Gradle suites and the full `ci-local.sh` / repro runs are as recorded by QA at `67fa0df`.

| Area | Verified on host (evidence) | Unverified on device (needs a physical Galaxy Z Fold 7) |
|---|---|---|
| CI gates | `ci-local.sh --strict`: **13/13 PASS**, 0 SKIP, 0 FAIL | Anything the gates cannot observe without hardware |
| Rust | `cargo test --workspace --locked`: **51/51** across 12 crates | Behavior of the same code on Snapdragon 8 Elite / Bionic |
| Lock-free UB | Miri: **25/25** across 6 crates (`telemetry_ring` 4, `audio_pipeline` 4, `input_mapper` 3, `exception_bridge` 3, `writewatch_tracker` 5, `pipeline_cache_store` 6) | Real multi-core, weak-memory ordering under game load |
| Android app | `:app:testDebugUnitTest`: **263/263** JVM tests (29 suites); `lintDebug` 0 errors, 12 non-fatal warnings | Compose rendering and interaction on the real cover/inner displays |
| Python tooling | `pytest`: **40/40**; `ruff`, `mypy --strict` clean; 7 config TOMLs and 3 telemetry fixtures validate | PGO profiles from real devices (none collected yet) |
| Xenia patches | **10/10** (`p01`-`p10`) apply to `has207/xenia-edge @ 8f8d7a3c`, individually and cumulatively | The patched Xenia core compiled, linked and run on device |
| Build and binary | Reproducible unsigned release APK (byte-identical across two clean builds); every `PT_LOAD` `0x4000`; `zipalign -P 16` OK; 0 SVE/SVE2/SME instructions; 0 `libvulkan.so` in `DT_NEEDED`; 0 `AudioTrack`; 0 `INTERNET` / `MANAGE_EXTERNAL_STORAGE` | Installing and launching the APK on Android 16 / One UI |
| Turnip ZIP handling | Hash pin, Zip-Slip, symlink, duplicate-entry, size/entry limits, CRC-32, ELF64 header/phdr checks, atomic extraction, persistence and rollback state machine (`turnip_loader` tests, incl. the real bundled ZIP) | Real `android_dlopen_ext` + `sphal` + sealed `memfd` load of `vulkan.ad08xx.so` on Android 16 SELinux; live Adreno 830 Vulkan instance/device creation; `TU_DEBUG=sysmem` effect |
| Signal ABI | `BionicLp64SigAction` layout is asserted at compile time against the NDK header layout (32 B; `sa_flags@0`, `sa_sigaction@8`) and cross-checked by unit test | A real `SIGSEGV`/`SIGBUS` raised by JIT or write-watch faults on Snapdragon 8 Elite reaching the handler and resuming |
| Memory / JIT | Host tests for the `memfd` arena, W^X policy checks and write-watch logic | 16 KiB kernel behavior, dual-mapped RW/RX JIT under Android SELinux, 4.5 GiB arena on-device |
| Audio / thermal | Ring buffer, lock-free render path and governor logic under test | Exclusive low-latency AAudio, Bluetooth reconnects, ADPF / `AThermal` behavior and sustained-performance/thermal limits |
| Fold UX | Posture classification, hinge safe-band and layout planner tests | Cover / Flat / Half-opened Flex transitions, hinge occlusion, pre-rotation presenter on the real panel |
| Input / storage | Input mapping, SAF handoff and leak-on-error tests | Physical gamepad (Bluetooth, USB-C) routing and SAF `ACTION_OPEN_DOCUMENT` on Android 16 |
| Telemetry HUD | Parser handles the compact 6-field snapshot; shows `n/a` for fields it does not carry | On-device measured FPS, frame-time percentiles, thermal headroom |
| Game compatibility | Not applicable on host; the Xenia C++ core is not linked in this release | Booting any title, retail-game compatibility, frame pacing, sustained FPS, per-game profiles (all marked `provisional = true`) |

Host-only means: no claim in the right column is made by this README. They stay open until you sideload the APK and report back.

---

## Per-game profiles

`app/src/main/assets/profiles/` holds the base `xenia-canary.config.toml` and six per-title overrides (`544307D5` Ninja Gaiden 2, `4D5307F1` Fable II, and provisional `4D530910`, `4D5307D5`, `45410968`, `4D53085B`). All are `provisional = true` until verified on a device. Precedence: user override > per-game profile > base. Fold 7 invariants are in `profiles/games/README.md`.

---

## Repository map and further reading

| Path | Contents |
|---|---|
| `app/` | Layer 6, Compose app (`:app`) |
| `emulator-core/` | Layers 3-5 (`:emulator-core`): `src/main/rust` (12 crates), `src/main/cpp` (bridges, FFI header), Kotlin `NativeRuntime` |
| `third_party/` | Pins and the Xenia patch queue (`patches/xenia/p01..p10`). The upstream tree is not vendored. |
| `contracts/` | JSON Schemas (driver manifest, config, telemetry ring) |
| `tools/data-pipeline/` | Python: telemetry parsing/validation, config validator, PGO ingest |
| `scripts/ci/` | Local gate runner and audits |
| `docs/architecture/` | Architecture package: [system design](docs/architecture/system-design.md), [ADRs](docs/architecture/adr/README.md), [contracts](docs/architecture/contracts/README.md), [toolchain matrix](docs/architecture/toolchain-matrix.md) |
| `docs/LESSONS-LEARNED-v0.1.md` | Engineering rules distilled from the Phase 3 audit |
| `AGENTS.md` | Non-negotiable implementation rules enforced by CI |
| `CHANGELOG.md` | Release notes |

There is no `LICENSE` or `THIRD_PARTY_NOTICES.md` in the tree yet. The bundled Turnip driver is MIT (Mesa) and Xenia is BSD-3; add the notices before distributing an APK.
