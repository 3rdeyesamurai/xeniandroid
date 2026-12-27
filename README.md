# Xenia Fold 7 APK

An Android (Kotlin / Jetpack Compose) front end, a Rust runtime, a thin C++ NDK bridge layer and a C++ emulator host, built to run a patched [`has207/xenia-edge`](https://github.com/has207/xenia-edge) Xbox 360 emulator core on one device: the **Samsung Galaxy Z Fold 7**.

> **Milestone M4. Verified on the build host, on an Android emulator and, for one title in one scene, on a Galaxy Z Fold 7.**
> With an upstream tree prepared (see [Build with the emulator core](#build-with-the-emulator-core)), `libxenia_android_core.so` contains the patched Xenia core and the app launches a title. Without one, the library builds with a stub host and the app says the core is not linked. The phone run is a single observation, not a benchmark or a compatibility result. Everything else on the device is unverified. What was and was not checked: [Verified and unverified](#verified-and-unverified). Commands and results: [`docs/architecture/m4-verification.md`](docs/architecture/m4-verification.md).

This project ships no games, BIOS/NAND dumps, keys or copyrighted art (`NG-2`). Every test fixture is synthetic.

Decision record for the emulator host and the Vulkan loader: [ADR-0011](docs/architecture/adr/0011-emulator-host-and-vulkan-loader-baseline.md). Derived constants: [`docs/architecture/wolfram-derivations.md`](docs/architecture/wolfram-derivations.md). Checklist for running a build on a device: [`docs/operations/fold7-sideload-verification.md`](docs/operations/fold7-sideload-verification.md).

---

## Contents

1. [Target hardware and runtime constraints](#target-hardware-and-runtime-constraints)
2. [Architecture (7 layers)](#architecture-7-layers)
3. [Build, test and reproducibility](#build-test-and-reproducibility)
4. [Build with the emulator core](#build-with-the-emulator-core)
5. [Install, game files and controls](#install-game-files-and-controls)
6. [Turnip A8xx Driver Manager and user ZIP import](#turnip-a8xx-driver-manager-and-user-zip-import)
7. [Verified and unverified](#verified-and-unverified)
8. [Known gaps](#known-gaps)
9. [Per-title presets](#per-title-presets)
10. [Repository map and further reading](#repository-map-and-further-reading)

---

## Target hardware and runtime constraints

| Item | Value |
|---|---|
| Device | Samsung Galaxy Z Fold 7 (cover display, unfolded flat, half-opened Flex posture) |
| SoC / CPU | Snapdragon 8 Elite (Oryon Gen 2). **No SVE/SVE2/SME**: all shipped code is built with `-sve,-sve2` and audited for zero such instructions (`GATE-C5`) |
| GPU | Adreno 830, driven through the device's own Vulkan driver. The Android system loader is opened at run time (`dlopen("libvulkan.so")`); the APK never links `libvulkan.so` (`GATE-C6`, `NG-5`). The bundled Mesa Turnip A8xx package can be selected and is loaded through the vendored libadrenotools hooked loader (ADR-0013); whether it loads and renders on the Fold 7 is **unverified on device** (see [Turnip](#turnip-a8xx-driver-manager-and-user-zip-import)) |
| ABI | `arm64-v8a` only |
| Android | `minSdk 35`, `compileSdk 36`, `targetSdk 36`. The test phone runs Android 17 (API 37) |
| Page size | The test phone's kernel uses **4 KiB** pages. The build is 16 KiB aligned so it also loads on 16 KiB kernels: every ELF `PT_LOAD` is aligned to `0x4000`, the APK is `zipalign -P 16`, and no host allocation hardcodes a page size (`page_size::host_page_size()`, `GATE-C4`, `EC-2`) |
| Memory model | Strict W^X (`EC-3`): no `PROT_READ|PROT_WRITE|PROT_EXEC` mapping. Guest RAM is one sparse 4.5 GiB `memfd` (Patch P2); JIT uses dual-mapped RW/RX `memfd` aliases (Patches P3, P4) |
| Audio | Native AAudio only; zero `android.media.AudioTrack` (`GATE-C9`). The host's `RustAudioDriver` (`host/host_audio.cc`) feeds the Rust ring; no upstream patch is involved |
| Permissions | Zero `INTERNET`, zero `MANAGE_EXTERNAL_STORAGE` (`NFR-14`); games come from the app's own folder or from a folder picked through the Storage Access Framework |
| Toolchain | NDK r29 (`29.0.14206865`, Clang 21), Rust 1.94.1 (LLVM 21.1.8) + cargo-ndk 4.1.2, AGP 9.5.3, Gradle 9.9.4, Temurin JDK 21, Miri `nightly-2026-12-16`; pins in `scripts/ci/toolchain-pins.env`, installed under `/workspace/toolchains/` |
| Upstream | `has207/xenia-edge @ 8f8d7a3c70a388715e58161fdddbc98f921d0b8a` plus the numbered patch queue in `third_party/patches/xenia/` (its [README](third_party/patches/xenia/README.md) lists the patches, notes that there is no P8, and gives the resulting tree hash). The source tree is fetched and patched at build time, not vendored |

---

## Architecture (7 layers)

```text
Layer 7  Android shell        :app            Kotlin / Jetpack Compose (Fold 7 UI)
Layer 6  JNI / NDK bridges    emulator-core   11 files in bridges/ (10 .cpp, 1 header), each < 200 lines
Layer 5  Rust runtime         emulator-core   14 crates (12 linked into the APK); external crates per ADR-0012; facade xe_rt_*
Layer 4  C ABI                xenia_host.h    xe_host_* (extern "C"); xenia_android_ffi.h for the runtime
Layer 3  C++ emulator host    emulator-core   host/: host.cc, host_ui.cc, host_audio.cc, host_input.cc (host_stub.cc without a core)
Layer 2  Xenia core           third_party     has207/xenia-edge + patch queue, built from source as static libraries
Layer 1  Android OS / HAL     SAF, AAudio, ADPF/AThermal, memfd, system Vulkan loader, input
```

Full diagram: [`docs/architecture/system-design.md`](docs/architecture/system-design.md).

### Layer 5: 14 Rust crates

`emulator-core/src/main/rust/` is one Cargo workspace of 14 crates ([ADR-0005](docs/architecture/adr/0005-twelve-crate-rust-workspace.md)). `xenia-android-runtime` is the facade that builds the `staticlib` linked into `libxenia_android_core.so`. It links the first 12 crates in the table. `gpu_mem_pool` and `xenos_texture` are library-only: they are tested in the workspace but are not linked into the APK.

External crates are allowed only as [ADR-0012](docs/architecture/adr/0012-external-rust-crate-policy.md) lists them, pinned with `=x.y.z` and locked in `Cargo.lock`:
- `rtrb` in `audio_pipeline`, the only external crate that ships in the APK;
- `offset-allocator` and `slotmap` in the library-only `gpu_mem_pool`;
- `assert_no_alloc` as a test-only dependency behind the `alloc_guard` feature.

`log`, `nonmax` and `version_check` come in transitively.

| Crate | Role |
|---|---|
| `xenia-android-runtime` | C ABI facade (`xe_rt_*`): lifecycle, title launch through the host (`xe_host_*`), status word, last error, driver-import FFI (`xe_driver_import_zip_fd`) |
| `page_size` | Host page size, alignment helpers, guest-arena and JIT `memfd` backing |
| `exception_bridge` | Async-signal-safe `SIGSEGV`/`SIGBUS` trampoline with `sigaltstack`; Bionic LP64 `sigaction` layout |
| `writewatch_tracker` | Lock-free dirty-page bitmap and range coalescer (`xe_ww_*`) |
| `audio_pipeline` | AAudio render path and SPSC ring (`xe_audio_render_stereo_f32` is lock-free) |
| `saf_vfs` | Detached SAF file descriptors, `pread` access |
| `xex_iso_reader` | XEX/ISO/GOD title probing and read-ahead reader |
| `input_mapper` | Gamepad event merging, deadzones, remapping (`#![forbid(unsafe_code)]`) |
| `adpf_governor` | Thermal-headroom ladder fed by `AThermal` (no ADPF hint session is created) (`#![forbid(unsafe_code)]`) |
| `telemetry_ring` | Cache-line-aligned telemetry ring, latest-slot seqlock, JSON/CSV export |
| `pipeline_cache_store` | Authenticated on-disk Vulkan pipeline-cache store with async flush queue (not connected to the core; upstream keeps its own shader storage under `<noBackupFilesDir>/xenia`) |
| `turnip_loader` | Driver manager: SHA-256, ZIP/ELF validation, atomic extraction, registry, loading through libadrenotools (ADR-0013) |
| `gpu_mem_pool` | Library-only, not in the APK: offset sub-allocation (`offset-allocator`), texture-cache handles with LRU and GPU-timeline retirement (`slotmap`), dense-first slab index (`#![forbid(unsafe_code)]`) |
| `xenos_texture` | Library-only, not in the APK: ports of upstream Xenos tiled addressing, packed mips and endian swaps, used as tested references (`#![forbid(unsafe_code)]`) |

### Layer 6: 11 thin NDK bridge files

`emulator-core/src/main/cpp/bridges/`. `GATE-C7` (`scripts/ci/check-bridge-loc.sh`) requires every file to be under 200 lines. The shared header `include/xenia_android_ffi.h` (260 lines) is outside `bridges/` and is a tracked QA note (`m-4`).

| File | Lines | Role |
|---|---:|---|
| `lifecycle_jni.cpp` | 109 | Runtime lifecycle, title launch, status, pause and stop JNI (`xe_rt_*`) |
| `surface_jni.cpp` | 38 | `ANativeWindow` hand-off for the game surface |
| `saf_fd_jni.cpp` | 41 | SAF file-descriptor hand-off |
| `input_ndk_bridge.cpp` | 59 | `AInputEvent` forwarding to `input_mapper` |
| `xenia_memory_bridge.cpp` | 53 | Guest-arena `memfd`, W^X JIT mapping, thread `sigaltstack` and fault-trampoline install |
| `xenia_telemetry_bridge.cpp` | 43 | Telemetry snapshot (`xe_tel_snapshot_hud`) and export |
| `aaudio_bridge.cpp` | 111 | AAudio stream and real-time callback into `audio_pipeline` |
| `adpf_ndk_bridge.cpp` | 107 | `APerformanceHint` / `AThermal` access |
| `vulkan_loader_bridge.cpp` | 17 | Forwards the driver-open request to `turnip_loader`; the Rust runtime owns the loader handle that Patch P1 reads |
| `driver_jni.cpp` | 90 | Driver list/import/select/delete JNI |
| `jni_utf8.h` | 113 | Java string to standard UTF-8 conversion shared by the bridges |

### Layers 3 and 4: C++ emulator host and its C ABI

`emulator-core/src/main/cpp/host/` implements `include/xenia_host.h` (`xe_host_*`) on top of the patched Xenia core: a UI thread and window over the app's `ANativeWindow`, an ImGui drawer for guest dialogs, the emulator thread, an audio system that feeds the Rust ring, an input driver that reads the Rust input mapper, and the pause and stop machinery. The Rust runtime calls it; the host calls back for audio, input, frame pacing, the Vulkan loader handle and the guest memory file. Without an upstream tree, `host_stub.cc` answers every call with `XE_STATUS_CORE_NOT_LINKED`. Rationale: [ADR-0011](docs/architecture/adr/0011-emulator-host-and-vulkan-loader-baseline.md).

### Layer 7: Compose Fold 7 UI

`app/src/main/kotlin/com/xenia/fold7/`. The shell has five destinations in this order: **Library, Drivers, Thermal, Controller, Play** (`ui/AppDestination.kt`). The theme is dark-only with WCAG-checked design tokens (`ui/theme/`).

| Package | Responsibility |
|---|---|
| `library/` | Title scanner for the app's games folder and for folders picked through the SAF, detached-fd hand-off |
| `drivers/` | Driver Manager: manifest parser, SHA-256 verifier, badges, registry, import/rollback/delete UI |
| `fold/` | Posture mapping (Cover / Flat / Flex) from Jetpack WindowManager, a synthesised 32 dp hinge safe band, game/controls layout planner, pre-rotation transform |
| `emulation/` | Game `SurfaceView` host (`EmulationScreen.kt`), title launch (`TitleLauncher`), status polling every 250 ms, pause on activity stop and when Play is left (`TitlePauser`), stop with process restart |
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

# Rust host tests (14 crates); the second run adds the no-allocation tests (GATE-C2d)
cargo test --manifest-path emulator-core/src/main/rust/Cargo.toml --workspace --locked
cargo test --manifest-path emulator-core/src/main/rust/Cargo.toml --workspace --locked --features alloc_guard

# Miri on the crates AGENTS.md section 5 lists (GATE-C3)
for c in audio_pipeline telemetry_ring writewatch_tracker pipeline_cache_store input_mapper exception_bridge gpu_mem_pool page_size; do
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

Release builds default to the `release-fat-fallback` Cargo profile (fat LTO). Pass `-PxeniaReleaseProfile=cross-lto` for Cross-Language ThinLTO (`gradle.properties`, ADR-0006). Reproducible builds use `-ffile-prefix-map` / `--remap-path-prefix` and `SOURCE_DATE_EPOCH`; `ci-local.sh --repro` compares two clean builds of the unsigned release APK.

The commands above are the Linux gate runner. The M4 build with the emulator core was done on a Windows 11 host; its toolchain and the commands that were run are in [`docs/architecture/m4-verification.md`](docs/architecture/m4-verification.md).

---

## Build with the emulator core

Without an upstream tree, `./gradlew :app:assembleDebug` builds `libxenia_android_core.so` with `host/host_stub.cc`: every host call returns `XE_STATUS_CORE_NOT_LINKED` (-18) and the app says the core is not linked. To link the core, prepare a patched upstream checkout and point Gradle at it.

1. Prepare upstream (the resulting tree hash is in the [patch queue README](third_party/patches/xenia/README.md)):

   ```bash
   git clone https://github.com/has207/xenia-edge.git <dir>
   git -C <dir> checkout 8f8d7a3c70a388715e58161fdddbc98f921d0b8a
   git -C <dir> submodule update --init --recursive
   for p in third_party/patches/xenia/p*.patch; do git -C <dir> apply --index "$PWD/$p"; done
   git -C <dir> write-tree   # compare with the hash in the patch queue README
   ```

2. Build with Gradle properties (all optional except the first):

   | Property | Meaning |
   |---|---|
   | `-PxeniaUpstreamDir=<path>` | Patched upstream checkout. Required to link the core. |
   | `-PxeniaUpstreamBuildDir=<path>` | Build tree for the upstream static libraries; reused when it exists. Use a separate directory per CPU baseline. |
   | `-PxeniaCmakeVersion=3.31.6` | SDK CMake version to use. |
   | `-PxeniaBaselineCpu=true` | Test build for the Android emulator: plain ARMv8.0. The x86_64 emulator image runs arm64 code through a native bridge that does not implement the instruction-set extensions the Fold 7 build uses. Never ship this build to a device as the performance build. |
   | `-PxeniaSideloadSigning=true` | Signs the release build with the machine's Android debug key so it can be sideloaded. The default release output is unsigned (ADR-0010). |
   | `-PxeniaReleaseProfile=cross-lto` | Rust/C++ cross-language LTO profile (default `fat-fallback`). |

   Example, optimized and sideloadable:

   ```bash
   gradlew :app:assembleRelease -PxeniaUpstreamDir=C:/dev/xf7/xenia-edge -PxeniaUpstreamBuildDir=C:/dev/xf7/build/xenia-arm64 -PxeniaCmakeVersion=3.31.6 -PxeniaSideloadSigning=true
   ```

The build host also needs the Slang shader compiler from the Vulkan SDK (`SLANGC_PATH`); `scripts/xenia-shader-cc.cmd` is the Windows wrapper for the shader compiler script. Rust host tests run under WSL on Windows.

### Debug and release variants

`debug` links the Rust runtime from the unoptimized `debug` profile and compiles the host glue without optimization; only the upstream archives are optimized. `release` uses the Rust `release-fat-fallback` profile and an optimized host. **Judge framerate on `release`**, never on `debug`. Outputs: `app/build/outputs/apk/debug/app-debug.apk`, and with `-PxeniaSideloadSigning=true` `app/build/outputs/apk/release/app-release.apk`. Package `com.xenia.fold7`, `minSdk 35`, `targetSdk 36`, `arm64-v8a` only.

---

## Install, game files and controls

- **Sideload:** `adb install -r <apk>`. Android refuses to update an installed build signed with a different key (`INSTALL_FAILED_UPDATE_INCOMPATIBLE`); uninstall it first with `adb uninstall com.xenia.fold7`. Uninstalling deletes the app's data, including the games folder, so move game files out first. The device checklist is in [`docs/operations/fold7-sideload-verification.md`](docs/operations/fold7-sideload-verification.md).
- **Game files:** put your own `.iso`, `.xex` or Games on Demand / Arcade package files in `Android/data/com.xenia.fold7/files/games/` on shared storage. You can also pick a folder through the system file picker in the Library; from a picked folder only `.iso` files are offered, because a document reaches the core as an open descriptor and a loose `.xex` or a package needs its sibling files. This project ships no game content.
- **Controller:** a physical gamepad (USB or Bluetooth) is required for gameplay. There is no on-screen touch controller. Guest dialogs (message boxes, the storage device selector, sign-in, create profile) can be answered with the gamepad, or by tapping the dialog. When a profile field is focused, the onboard keyboard types the gamertag; tap **Create** to finish.
- **Framerate on a device:** use the `release` build and turn on "Telemetry HUD" on the Thermal screen. The first HUD row is a badge that reads `ON-DEVICE` for frames from the native telemetry ring on a physical device and `SIMULATED DATA` otherwise.

---

## Turnip A8xx Driver Manager and user ZIP import

Open **Drivers** in the app (screen title "Driver manager"). The bundled Turnip package is a Mesa HAL module that exports only `HMI`; it is not a Vulkan loader and needs the `sphal` libraries (`libcutils.so`, `libhardware.so`, `libsync.so`) that an app's linker namespace cannot reach. [ADR-0013](docs/architecture/adr/0013-turnip-adrenotools-sustained-30-and-pipeline-cache.md) makes it loadable through **libadrenotools**, vendored and patched in `third_party/libadrenotools/` and shipped as `libadrenotools.so`, `libhook_impl.so` and `libmain_hook.so` next to `libxenia_android_core.so`. libadrenotools loads a private copy of the system Vulkan loader whose driver lookup is hooked to load Turnip from `filesDir/drivers/<driver_id>/`. Nothing links these libraries; they are opened only when a custom driver is selected. **Whether Turnip loads, renders correctly or runs faster on the Fold 7's Adreno 830 is unverified on device**; the only recorded load attempt (on the Android emulator, before libadrenotools) failed on `libcutils.so`. Background: [ADR-0011](docs/architecture/adr/0011-emulator-host-and-vulkan-loader-baseline.md) and ADR-0013.

Import, validation and registry rules, enforced by `turnip_loader` (Rust) and mirrored in the Kotlin Driver Manager:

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

The loading rules below are ADR-0013's design. None of them has run on a device.

- **Selecting a driver restarts the app.** A Vulkan loader cannot be swapped once used, so the driver is opened once per process, at start-up and before any title, with `xe_turnip_open_vulkan`. That function checks that the three hook libraries are in `nativeLibraryDir` (they are, only because the APK uses `useLegacyPackaging = true`), re-checks the driver library's SHA-256, and calls `adrenotools_open_libvulkan`. A second driver choice in the same process is refused. The **Device driver** entry clears the selection.
- **Success is proven, not assumed.** libadrenotools falls back to the device's own driver without an error when the custom driver fails to load, so a returned handle proves nothing. The runtime creates a throw-away Vulkan instance (`xe_rt_probe_vulkan_driver`) and accepts the driver only if it reports `VK_DRIVER_ID_MESA_TURNIP`. Otherwise it drops the custom loader, the title runs on the system loader, and the Driver Manager shows `Driver not loaded (<reason>); the device's own Vulkan driver stays in use`.
- **Fallback goes to the device driver**, not to another Turnip package. A start that crashed while opening a driver deactivates that driver at the next start and says why. `adb shell setprop debug.xf7.custom_driver 0` turns custom drivers off without clearing app data.
- Host builds use `dlopen(RTLD_LOCAL|RTLD_NOW)`.
- **`TU_DEBUG=sysmem`** toggle: for GMEM-related visual glitches. The runtime exports `TU_DEBUG=sysmem` once at `xe_rt_init`, so the switch applies at the next app start. Its effect on a real Turnip driver is unverified.
- **Delete:** user-imported drivers can be deleted (the bundled driver cannot), except the one loaded in the running process (restart the app first).
- **Bundled driver recovery:** the Driver Manager re-hashes the packaged ZIP and re-imports it into native code each time it starts, so the bundled driver is restored if its extracted copy is missing.

---

## Verified and unverified

Checks ran on the build host, on an Android emulator and on one Galaxy Z Fold 7. Exact commands and results: [`docs/architecture/m4-verification.md`](docs/architecture/m4-verification.md). Constants derived with Wolfram: [`docs/architecture/wolfram-derivations.md`](docs/architecture/wolfram-derivations.md). The repository forbids game content, so the guests used on the build host and the emulator are the synthetic fixtures from `scripts/smoke/make_synthetic_guest.py` (small PowerPC ELF and disc-image fixtures, a title-ID-only XEX header and an invalid file).

| Where | What was checked |
|---|---|
| Build host | Rust `fmt`, `clippy` and tests; Kotlin unit tests; Python pipeline tests; the source gates (`scripts/ci/check-*.sh`); `scripts/ci/apk_audit.py` on the built APKs; the patch queue applied to the pinned upstream commit; the libadrenotools re-vendor check (`revendor.sh --check`) and a standalone NDK r29 build of its three libraries, audited with `apk_audit.py` (`CHECKS=C4,C5,C6,ADT`) |
| Android emulator (x86_64 Android 16 image, API 36, arm64 code through the image's native bridge, 4 KiB pages, host GPU through gfxstream) | Install and library scan; a failing launch with its error text; a synthetic guest that executes translated PowerPC code and reaches the kernel's syscall handler; the same guest launched from a disc image in the app's folder and from a disc image in a folder picked through the SAF; the per-title preset found and applied; pause and resume (activity stop and leaving Play); display rotation while a title runs; the display-rate vote; stop with process restart; a failed launch followed by a good one in one process; the Driver Manager's refusal reason; a controller remap with an injected gamepad key |
| Galaxy Z Fold 7 (`SM-F966U`, Android 17, API 37, Snapdragon `SM8750`, 4 KiB kernel pages) | The sideload-signed release APK was installed and run with the core linked (the HUD badge reads `ON-DEVICE`). A disc image the device owner supplied (title ID `4156084E`) was picked from the Library, booted, reached gameplay with a gamepad and rendered correctly on the phone's own Adreno 830 Vulkan driver. No custom driver was loaded or needed. |

The phone's overlay showed 30 FPS (the title's own rate) while the phone was cool, and 24 and 20 FPS when the thermal governor capped it. These are observations of one title in one scene. They are not a benchmark: do not read them as a compatibility result or as a claim for any other title.

The thread bins and upstream patches P17 and P18 were measured in the same title's opening scene: the log writer's kernel time is gone, and the bins and P17 made no measurable difference there (section 8 of the verification record).

The surgical `Guest CPU*` preferred-core pin and Turnip/stock-driver thermal parity are implemented and cover-tested on the build host, but their affinity masks, FPS and skin-temperature effects are **unverified on a Galaxy Z Fold 7**. No device claim is made until `Cpus_allowed_list` traces are captured for Cool, Warm/Throttled and the kill switch with both Vulkan paths.

The M5 memory and pacing work on branch `fable/m5-perf-60fps` ([`docs/architecture/perf-60fps.md`](docs/architecture/perf-60fps.md)) has been on the phone once. A debug APK of that branch, built with the stub host (core not linked, because the upstream build lacked a submodule), installed and launched on the same Fold 7 (4 KiB kernel pages). It survived going to the home screen (`onStop`) without a crash. Nothing else was checked or measured. No title ran, and every performance effect of the M5 changes (allocators, audio ring, FIFO present mode P19, PGO) is unverified on device.

Not checked on the phone: any other title, the custom-driver (Turnip) path through libadrenotools (it is loadable by design and unverified on device), save and load, sessions longer than about 40 minutes, the foldable hinge postures, audio quality, and any measurement on battery power (the phone was on USB power throughout). The emulator run proves nothing about the Fold 7. All of that stays open until the checklist in [`docs/operations/fold7-sideload-verification.md`](docs/operations/fold7-sideload-verification.md) is run on a device.

---

## Known gaps

- On-device framerate and behaviour beyond the single observation in [Verified and unverified](#verified-and-unverified): unverified.
- Turnip: loadable through libadrenotools (ADR-0013); loading and rendering on the Fold 7 are unverified on device. Changing the driver restarts the app.
- No on-screen touch controller: a gamepad is required for gameplay. Guest dialogs, including create-profile, accept taps and the onboard keyboard.
- No rumble; no Xbox music player (XMP) audio.
- The pipeline cache store (`xe_pcs_*`) is not connected to the core; upstream keeps its own shader storage under `<noBackupFilesDir>/xenia`.
- A guest thread that never reaches a safepoint keeps a pause request pending (the state stays RUNNING).
- The JIT timebase constant derived with Wolfram (W1) is not applied.
- One title per process: stopping a title that has started restarts the app's process.

---

## Per-title presets

`app/src/main/assets/profiles/` holds the base `xenia-canary.config.toml` and per-title preset files named by title ID (`games/<TITLEID>.toml`, six of them). A preset is a setting, not a test result: none of them has been run on a device. The app writes each preset to `<filesDir>/xenia/config/<TITLEID>.config.toml` only when that file does not exist yet, and upstream's own config loader reads it. Details and invariants: [`app/src/main/assets/profiles/games/README.md`](app/src/main/assets/profiles/games/README.md).

---

## Repository map and further reading

| Path | Contents |
|---|---|
| `app/` | Layer 7, Compose app (`:app`) |
| `emulator-core/` | Layers 3-6 (`:emulator-core`): `src/main/rust` (14 crates, 12 linked into the APK), `src/main/cpp` (`bridges/`, `host/`, the `xenia_host.h` and `xenia_android_ffi.h` headers), Kotlin `NativeRuntime` |
| `third_party/` | Pins, the Xenia patch queue (`patches/xenia/`, the numbered patch queue; the upstream tree is not vendored) and the vendored, patched libadrenotools (`libadrenotools/`) |
| `contracts/` | JSON Schemas (driver manifest, config, telemetry ring) |
| `tools/data-pipeline/` | Python: telemetry parsing/validation, config validator, PGO ingest |
| `scripts/ci/` | Local gate runner and audits |
| `docs/architecture/` | Architecture package: [system design](docs/architecture/system-design.md), [ADRs](docs/architecture/adr/README.md), [contracts](docs/architecture/contracts/README.md), [toolchain matrix](docs/architecture/toolchain-matrix.md), [ADR-0011](docs/architecture/adr/0011-emulator-host-and-vulkan-loader-baseline.md), [M4 verification](docs/architecture/m4-verification.md), [Wolfram derivations](docs/architecture/wolfram-derivations.md) |
| `docs/LESSONS-LEARNED-v0.1.md` | Engineering rules distilled from the Phase 3 audit |
| `AGENTS.md` | Non-negotiable implementation rules enforced by CI |
| `docs/operations/fold7-sideload-verification.md` | Checklist for running a build on a Fold 7 |
| `CHANGELOG.md` | Release notes |

[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) at the repo root holds the notices for the Rust crates compiled into the APK (today only `rtrb 0.4.1`, used under MIT), for libadrenotools and liblinkernsbypass (BSD-2-Clause) and for the bundled Turnip driver (MIT, Mesa). It does not yet cover Xenia (BSD-3). There is no `LICENSE` file. The APK itself carries no notices: no notices file is packaged and there is no licences screen. Adding the missing notices and packaging them into the APK are open follow-ups that must be done before public distribution.
