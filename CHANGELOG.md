# Changelog

All notable changes to Xenia Fold 7 APK are documented in this file. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses [Semantic Versioning](https://semver.org/) pre-release tags.

Milestone labels below (M0-M4) follow the implementation branches and commit scopes. `docs/architecture/work-breakdown.md` plans the same work under slightly different numbers (for example, it schedules the Turnip loader as M3, while the commit that landed it is scoped `m2`).

## [Unreleased]

M4: the patched Xenia core is built from source and linked into `libxenia_android_core.so`, and the app launches a title through it. **Verified on the build host, on an Android emulator and, for one title in one scene, on a Galaxy Z Fold 7 (`SM-F966U`, Android 17, 4 KiB kernel pages). The phone run is one observation, not a benchmark.** What was and was not checked: [`README.md`](README.md#verified-and-unverified). Commands and results: [`docs/architecture/m4-verification.md`](docs/architecture/m4-verification.md). Decision record: [ADR-0011](docs/architecture/adr/0011-emulator-host-and-vulkan-loader-baseline.md). Derived constants: [`docs/architecture/wolfram-derivations.md`](docs/architecture/wolfram-derivations.md).

### Added
- Fullscreen play: the Play screen hides the system bars and the app navigation (Back returns to the library). Four seconds after a title starts running, the Session panel and HUD fade to 97% transparent; touching the screen shows them again. Stop works only while the panel is visible.
- C++ emulator host (`emulator-core/src/main/cpp/host/`, C ABI `xenia_host.h`, `xe_host_*`): UI thread and window over the app's `ANativeWindow`, a real ImGui drawer for guest dialogs, emulator thread, AAudio-backed audio system, input driver over the Rust input mapper, cooperative pause and one-title-per-process stop (`1e1eb0b`, `2b267f3`, `4dc1545`). Without an upstream tree, `host_stub.cc` answers every call with `XE_STATUS_CORE_NOT_LINKED`.
- Native build of the patched upstream tree: `:emulator-core:xeniaUpstreamBuild` and `cmake/xenia-upstream.cmake`, driven by `-PxeniaUpstreamDir`, `-PxeniaUpstreamBuildDir` and `-PxeniaCmakeVersion` (`cb00256`, `77a4e2e`).
- `-PxeniaBaselineCpu=true`: plain ARMv8.0 test build for the Android emulator, whose native bridge does not implement the Fold 7 instruction-set extensions (`302e0dc`).
- `-PxeniaSideloadSigning=true`: signs the release build with the machine's Android debug key so the optimized build can be sideloaded (`9ffabde`).
- Rust runtime facade over the host (`xe_rt_launch_title`, `xe_rt_core_status`, pause, stop, last error) and the frozen pause, status, error and input-connection contract (`ffde55f`, `4244a51`).
- App launch flow: `TitleLauncher`, `TitlePauser`, status polling, stop with process restart, exact 16:9 viewports for the inner display, cover display and tabletop posture, and a screen that says when the core is not linked (`b1e14d9`, `6a4c27e`, `bb22b1e`).
- Library: titles from the app's own games folder (`.iso`, `.xex`, Games on Demand and Arcade packages) and `.iso` files from folders picked through the Storage Access Framework (`1f673a1`).
- Per-title presets are installed to `<filesDir>/xenia/config/<TITLEID>.config.toml`. An app update replaces a preset nobody edited, keeps an edited one, and saves a preset of unknown origin as `.bak` before replacing it.
- The host votes for the display rate a title presents at with `ANativeWindow_setFrameRate` (`9c408fe`).
- Upstream patches P11 (FFmpeg for XMA), P12 (`XENIA_ANDROID_MARCH`), P13 (`vulkan_debug_utils` cvar, off on Android), P14 (an ELF module is not treated as a XEX) and P15 (descriptor-backed `/proc/self/fd/N` paths) (`cd925f7`, `302e0dc`, `8268eb4`, `733527a`).
- Synthetic launch fixtures (`scripts/smoke/make_synthetic_guest.py`): a PowerPC ELF, disc images, a title-ID-only XEX header and an invalid file (`cd925f7`, `3a6ee9f`).
- ADR-0011, `docs/architecture/m4-verification.md` and `docs/architecture/wolfram-derivations.md` (`9f84b43`).
- Thread bins (`xe_rt_apply_thread_bins`, called from the host's tick): the graphics command, frame limiter, audio, guest scheduler, guest I/O and kernel dispatch threads are bound to the cores below the highest `cpu_capacity`; a thread that is busy for 72% of a core is released and is bound again below 46%. The guest processor threads keep every core. `setprop debug.xf7.thread_bins 0` turns it off. The constants are W10 to W13 in `docs/architecture/wolfram-derivations.md`. On the one phone and scene measured the bins made no measurable difference, because the kernel already placed these threads that way (`070c895`).
- Thread placement (ADR-0014, ADR-0015): the busiest `Guest CPU*` thread is pinned to the highest-`cpu_capacity` cores, and a second one joins it when it fills its core. Shader compilers, audio, graphics-service, log and light guest threads stay on the slower cores in every thermal tier. Mesa Turnip and the stock driver share the same governor. Effects on a title are unverified on device.
- Upstream patch P23: a failed `vkQueueBindSparse` logs its `VkResult`, the bind count and the recent submissions.
- Upstream patches P17 (the idle graphics command thread spins 200 times and then blocks on its event, instead of 500 `sched_yield` calls) and P18 (the log writer blocks while idle). P18 removed the log writer's 4.1% of a core on the phone; P17 made no measurable difference in the scene measured (`5939eb9`).
- `vulkan_submission_thread` setting, off by default: records and submits Vulkan command buffers on a thread of their own (upstream patch P28, ADR-0017). Five runs each way in `4156084E` on the phone show no frame rate gain (median 24.7 FPS with it, 25.9 without, overlapping) and about a third more processor time for graphics commands. With it on or off, a Vulkan submission that fails is handled as a lost device and not tried again.
- The HUD snapshot carries `thermal_headroom` and `driver_name`, and the overlay shows both (`7baf80c`).
- With a custom driver selected, the host asks for linear display buffers, because Turnip cannot read the compression state of the phone's buffers. This is not enough on its own: Turnip still showed a black picture on the Fold 7 with it. The device's own driver keeps compressed buffers.

### Changed
- Every title now gets `occlusion_query = "fast"`, `spirv_native_estimates = true` and `alu_round_toward_zero = false` from the base profile; a title can override each (ADR-0016). Without the console's rounding the opening view of `4156084E` needs about 13% less graphics work per frame on the Fold 7 (median 165 against 190, in multiples of a fixed-size copy in the same frame; 5 and 6 alternating runs, ranges 159-168 and 183-195). The frame rate on the hot phone did not measurably change (median 14.3 and 14.1 FPS, ranges overlap), and temperature was not compared.
- Thermal thresholds: Warm enters at headroom 0.92 (42.6 C on the Fold 7) and Throttled at 0.97 (44.1 C) (ADR-0015).
- The thermal governor lowers a title's frame rate (Warm 30 FPS, Throttled 20 FPS) only with Thermal Mode on, in every title (ADR-0018). `534507F2` was held to 30 FPS a few seconds into its first level, once the Fold 7 reached 42.6 C.
- Direct3D 9 fast clears no longer convert the render target to depth and back, in every title that uses them (patch P31, `depth_fill_as_clear`). In the opening view of the first level of `534507F2` on the Fold 7 (2026-12-29) graphics work fell by 15%, from a median 14.0 to 11.9 million cycles per frame (5 alternating runs each; ranges 12.5 to 14.1 and 11.3 to 12.4). The gain shows when the phone is hot: the last three runs of each, at 675 to 849 MHz, gave 53 to 57 FPS without it and 58 to 59 FPS with it. `41560816` was started with it up to its title screens and drew correctly; its frame rate was not compared. No other title has been checked.
- Thread bins leave out cores with less than half of the largest `cpu_capacity` when faster ones remain, so guest, graphics command and shader compiler threads stay off the two efficiency cores of the Exynos 2500 (`SM-S741U`: 249 of 1024). The bins of the Fold 7 are the same. Effect on a title unmeasured.
- Pixel shader outputs are not `Invariant` on Samsung's Xclipse driver, whose compiler fails an internal check on them (patch P32).
- New pipelines are compiled quickly first on Samsung's Xclipse driver and replaced by optimized ones when no others are being created (patch P33, `vulkan_quick_pipelines`), so new objects are missing for a shorter time. In the first launch of `4156084E` on the `SM-S741U` before this patch, stand-ins were shown for a median 2.7 s and up to 7.8 s.
- The emulator uses about 165 MB less memory shortly after a launch: audio decoders are allocated when a title first uses them, and code translators left over from the launch are freed (patch P34). Measured in `4156084E` on the `SM-S741U`, three alternating runs each: the native heap is 389-401 MB instead of 556-571 MB. No change in memory stalls was measurable.
- Guest threads that wait for a taken lock no longer hold up the thread that owns it: a store-conditional of an unchanged value publishes in one step without claiming the reservation (patch P35). In the opening mission of `4156084E` on the `SM-S741U`, one run with the patch shows 28.3-29.2 FPS over three 48 s traces, and earlier play without it 6.1-16.0 FPS over four 50 s traces. The two were not run as controlled pairs.
- The Vulkan loader handle for P1 comes from the Rust runtime and is the Android system loader opened at run time; `libvulkan.so` is never a `DT_NEEDED` entry (`baf3c35`, ADR-0011, amends ADR-0004 decision 4).
- Thermal governor: base target is 60 fps; the target reaches upstream's `framerate_limit` only while the thermal tier is above Cool, and the profile's own limit is restored at Cool. `TU_DEBUG=sysmem` is exported once at `xe_rt_init`, so the switch applies at the next app start (`5b094e3`, `ce0808e`, `7c3ab3c`).
- Launch hands the runtime a duplicate of the SAF descriptor and keeps it until the next launch or shutdown (`5b094e3`, `733527a`).
- Profiles: every setting is keyed to its upstream cvar category and `contracts/config.schema.json` is generated from one table in `tools/data-pipeline/src/xenia_data/config/cvars.py`; `vulkan_mid_frame_submission_draws` is 1312 (`694a76d`).
- Native stick deadzone defaults to 0.06 as a drift guard; L2/R2 reported only as key codes count as full triggers and held keys are released on remap (`24534cb`, `dd8237c`).
- The 5.1 to stereo downmix includes the LFE and -3 dB surrounds (`af92fef`).
- Driver Manager says which Vulkan driver is in use and why a chosen one was not loaded (`94724ae`).
- The Java string bridge converts with standard UTF-8 and the 4 KiB-constant scan covers the host sources (`52ddacd`).
- The SVE gate detects undecodable words and runs on a Windows host (`f112f88`).
- The error text for a title whose executable cannot be loaded names the cause (`a2719fe`).

### Fixed
- A zero-timeout poll of a semaphore no longer fails while permits are free because another thread is waiting on it too (patch P36, every title). `4156084E` froze for good after about nine minutes, twice, with its render thread waiting for itself on the path for a full command queue.
- A store-conditional of an unchanged value orders the thread's earlier stores and cancels other reservations (patch P35, every title); `scripts/smoke/reservation_stress.cc` checks the scheme on a device.
- Effects that use the screen position draw correctly on the device's own driver, in every title. With the `DenormFlushToZero` execution mode, the Adreno 830 driver 0800.64.8 gives pixel shaders a `gl_FragCoord` of 0; patch P30 does not request that mode on Qualcomm's driver. In the first level of `534507F2` on the Fold 7 (2026-12-29) the flamethrower's heat haze covered the flames with flat squares and the character and rocks had no shadows; both draw correctly with the patch. Other titles have not been checked with it.
- AAudio stream control is serialised, the disabled flag is honoured and the same-surface size is guarded (`732b9d7`).
- A launch is guarded against a busy host before bad TOML, the pause sweep stays off a replaced kernel and audio is muted on the worker (`4dc1545`).
- The process ends after a failed teardown, and the app pauses when Play is left (`6a4c27e`).
- The SDK directory is resolved through `androidComponents` (`2f70cd1`).
- The overlay and the diagnostics export named a bundled driver as verified while the system driver was rendering, and the overlay showed no thermal headroom (`7baf80c`).
- In landscape on the cover display the Library's heading and Folders card filled the screen and the game list under them could not be reached; they now scroll with the list (`f951a1c`).
- A title crashed the process at its first guest stack switch on the Fold 7. Patch P16 registers each JIT function's unwind entry on its own, and the C++ runtime is linked statically (`-DANDROID_STL=c++_static`), so the APK holds one unwinder and does not contain `libc++_shared.so` (`4f460b6`).
- `454108EF` ended with `VK_ERROR_DEVICE_LOST` when its PRESS START screen appeared, on the device's own driver. Patch P29 stops attaching the alpha companion images of `2_10_10_10_FLOAT` render targets on Qualcomm's driver, which hangs in draws with them. On the Fold 7 (2026-12-27) every run with them ended there within 18 s; three runs without them stayed at the screen at 30 FPS, the profile's cap. Applies to every title.
- `415607DE` ended at its menu on the device's own driver with `VK_ERROR_DEVICE_LOST`. The Adreno 830 driver 0800.64.8 hangs in vertex shaders that index both the reciprocal and the inverse square root lookup table; upstream patch P24 adds `spirv_native_estimates`, which uses the host's instructions, and the title's preset sets it.
- Texture uploads no longer stall the graphics thread on the device's own driver, in every title. Patch P25 uses `vkCmdCopyBufferToImage` there, because Qualcomm's `vkCmdCopyImage` allocates kernel memory on each call. On the Fold 7 (2026-12-27) the `415607DE` menu went from 4.8 to 21.6 FPS (HUD, one run each). In the opening level of `4156084E`, five alternating runs per side with controller input that was not scripted: kernel time of the graphics thread 39-64% of a core before and 5-6% after; median FPS per run 10.8-12.9 before (four runs; the fifth reached the level for only 4 s) and 17.6-21.1 after.
- Saved shaders and pipelines are kept in `noBackupFilesDir` instead of `cacheDir`, which Android may empty while storage is low. On the Fold 7 with 1.5 GB free every launch started with 0 saved shaders; it now loads what earlier launches saved (`4156084E`: 273 shaders and 290 pipelines on the second launch).
- With `occlusion_query = "fast"` a draw inside an occlusion measurement no longer stalls the title while its pipeline compiles (patch P26). In the opening level of `4156084E`, with controller input that was not scripted, the graphics thread waited 14-17 s for pipelines in each of six runs before; 7.5 s, all outside occlusion measurements, on the first launch with this and the saved shaders; and under 0.01 s in each of three later launches.
- A new scene no longer freezes a title until all of its pipelines are compiled, in every title. Patch P27 limits that wait to 0.5 s per frame (`async_shader_max_wait_ms`); what is still compiling appears as soon as it is ready. With no saved shaders, the longest frozen frame on the way into the opening level of `4156084E` is 0.77-0.82 s in 5 runs and 10.7-12.3 s in 6 alternating runs with the limit off.

### Removed
- Patch P8 (an upstream audio driver). Audio output is the host's `RustAudioDriver`, which needs no upstream change; the queue has no P8 (`94dba65`).

### Known gaps
- `534507F2` is limited by the graphics clock. The opening view of its first level takes 11.3 to 12.4 million graphics cycles per frame on the Fold 7 with patch P31 (5 runs on 2026-12-29, clock 739 to 861 MHz), so its frame rate falls as Android lowers the clock on a hot phone. Fused multiply-adds in pixel shaders, host filtering of 16-bit float textures, no anisotropic filtering, no border color fractions and render passes instead of dynamic rendering, all together and without P31, made no difference (13.2 and 13.5 against 13.2 and 13.3; two alternating runs per side).
- `415607DE` draws its menu at about 20 FPS on the device's own driver with the GPU 99% busy and the phone throttled. Its opening campaign cinematic plays at 30 FPS; play after that is untested.
- The first time a title reaches a scene, objects may appear up to a few seconds late while their pipelines compile. A one-off render to a texture that takes longer than 0.5 s to compile may stay incomplete; `async_shader_max_wait_ms = 0` in the title's profile waits for everything.
- The bundled Turnip driver shows a black picture in `415607DE` while the title runs with sound. With `TU_DEBUG=sysmem` off the title stops at frame 1 and the phone needed a reset.
- On-device framerate and behaviour are known for one title in one scene on one phone ([`docs/architecture/m4-verification.md`](docs/architecture/m4-verification.md), section 8).
- The diagnostics export writes placeholders for the device model, the title ID and the verification status.
- The bundled Turnip driver is unusable until a hooked loader (libadrenotools, not vendored) is added; the device's own Vulkan driver is used.
- No touch controls (a gamepad is required), no rumble, no Xbox music player audio.
- The pipeline cache store is not connected to the core.
- A guest thread that never reaches a safepoint keeps a pause request pending.
- The JIT timebase constant derived with Wolfram (W1) is not applied.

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
