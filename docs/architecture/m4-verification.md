# M4 Verification Record

- **Dates:** 2026-12-21 (build host and emulator), 2026-12-22 (build host and phone)
- **Code:** branch `fable/m4-core-integration`. Sections 2, 3 and 8 describe commit `070c895`; section 4 ran on commit `a2719fe`.
- **Upstream:** `has207/xenia-edge` at `8f8d7a3c70a388715e58161fdddbc98f921d0b8a` with the patch queue in `third_party/patches/xenia/` (tree `9ff16932e858154cee54e1f785f54d008138b1d8`)

**Scope.** Sections 2 and 3 ran on the build host. Section 4 ran in the Android emulator on commit `a2719fe` and has not been repeated on a later commit. Section 8 ran on one Galaxy Z Fold 7 with one title, a disc image the phone's owner supplied (title ID 4156084E), in one scene. Section 8 records what that title did in that scene on that phone; it is not a benchmark and says nothing about another title. The phone uses 4 KiB pages, so 16 KiB pages at run time are unverified. The checklist for a device is `docs/operations/fold7-sideload-verification.md`.

## 1. Environment

| Item | Value |
|---|---|
| Build host | Windows 11; Rust host checks under WSL (Linux) |
| Android toolchain | NDK r29 (29.0.14206865), SDK CMake 3.31.6 (`-PxeniaCmakeVersion`), JDK 21, Gradle 9.9.4, AGP 9.5.3, Kotlin 2.4.21 |
| Rust | 1.94.1, target `aarch64-linux-android`, `cargo-ndk` |
| Shader compiler | `slangc` from the Vulkan SDK (`SLANGC_PATH`) |
| Emulator | Android Emulator 37.3.10.0, x86_64 Android 16 image (API 36), started with `-gpu host` |
| Emulator execution | arm64 code runs through the image's native bridge (`libndk_translation.so`); 4 KiB pages; display 1968x2184 |
| Emulator Vulkan device | `Goldfish GFXStream` over the host's desktop GPU, Vulkan 1.3 |

## 2. Host checks

| Check | Command | Result |
|---|---|---|
| Rust format | `cargo fmt --all -- --check` in `emulator-core/src/main/rust` | clean |
| Rust lints | `cargo clippy --workspace --all-targets --locked -- -D warnings` | clean |
| Rust tests | `cargo test --workspace --locked` | 83 passed, 0 failed, 12 crates |
| Kotlin unit tests | `gradlew :app:testDebugUnitTest` | 31 suites, 318 tests, 0 failures, 0 errors, 0 skipped |
| Python pipeline tests | `python -m pytest` in `tools/data-pipeline` (Windows) | 56 passed, 2 skipped, 4 failed |
| Bridge size gate | `scripts/ci/check-bridge-loc.sh` | ok: 11 bridge files, all under 200 lines |
| Page-size gate | `scripts/ci/check-no-4kb-hardcode.sh` | ok: no hardcoded 4 KiB constants |
| Unsafe gate | `scripts/ci/check-unsafe-safety.sh` | ok: 12 crate roots, every `unsafe` block has its `// SAFETY:` line |
| Patch queue | apply `p*.patch` in file-name order to the pinned commit in a scratch index, then `git write-tree` | `9ff16932e858154cee54e1f785f54d008138b1d8` |
| Build with the core | `gradlew :app:testDebugUnitTest :app:assembleDebug :app:assembleRelease -PxeniaUpstreamDir=<upstream> -PxeniaUpstreamBuildDir=<build tree> -PxeniaCmakeVersion=3.31.6 -PxeniaSideloadSigning=true` | BUILD SUCCESSFUL |
| Build without the core | `gradlew :app:assembleDebug -PxeniaCmakeVersion=3.31.6` | BUILD SUCCESSFUL; `libxenia_android_core.so` is 2,572,712 bytes (the stub host) |

The four failing Python tests are in `tests/test_pgo_pipeline.py`. Each writes a `#!/usr/bin/env python3` stub and executes it as a program, which Windows refuses (`WinError 193`). They were not run on Linux.

## 3. Device APKs

Built from the commit above for the Fold 7 CPU baseline.

| File | Bytes | SHA-256 |
|---|---|---|
| release, signed for sideloading | 35,884,998 | `a26d3d5bb081ce1582c9b4ca1e82dcd15b6791e235dda89e8c88de0b60bf3206` |
| debug | 52,610,726 | `b742d89c06d3410d3fc21bd48b6394d52bb4653fa59e91ec77ec83deddfe639c` |

| Check | Command | Result (both APKs unless noted) |
|---|---|---|
| APK audit | `scripts/ci/apk_audit.py <apk>` | 0 violations |
| 16 KiB ELF alignment | `scripts/ci/check-elf-16kb.sh <apk>` | 0 violations; every `PT_LOAD` segment of `libxenia_android_core.so` is aligned to 0x4000 |
| No direct Vulkan link | `scripts/ci/check-no-libvulkan.sh <apk>` | 0 violations; `DT_NEEDED` is `libaaudio.so`, `libandroid.so`, `liblog.so`, `libdl.so`, `libm.so`, `libnativewindow.so`, `libc.so`; the C++ runtime is linked statically and the APK holds no `libc++_shared.so` |
| No SVE | part of the APK audit | release: 2,301,950 instructions scanned; debug: 2,475,424; 0 SVE, SVE2 or SME; 4 literal-pool data words on the audit's allow list |
| Permissions | `scripts/ci/check-no-internet-perm.sh <apk>` | no `INTERNET`, no `MANAGE_EXTERNAL_STORAGE`; the one `uses-permission` entry is the app's own `DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION` |
| Audio API | `scripts/ci/check-no-audiotrack.sh <apk>` | 0 `android.media.AudioTrack` references |
| Signature (release) | `apksigner verify --verbose --print-certs` | verifies with APK Signature Scheme v2; certificate `CN=Android Debug`, the build machine's debug key |
| Manifest (release) | `aapt2 dump badging` | `com.xenia.fold7`, `versionCode 1`, `versionName 0.1.0-m0`, target SDK 36, `arm64-v8a` |

The release `libxenia_android_core.so` is 24,222,464 bytes and exports 79 functions, 29 of them JNI entry points. As a control that this is the device build and not the emulator test build, its disassembly holds 1,583 RCPC load instructions (`ldapr` family) and 1,664 LSE atomic instructions by mnemonic count; the emulator test library of section 4 held no RCPC loads.

`scripts/ci/audit-selftest.sh` assumes a Linux NDK path, so it was not run. Its controls were run by hand against the same `apk_audit.py` with fixtures built by the Windows NDK: 12 expectations, 0 failures (a NEON library passes; a run-time `dlopen("libvulkan.so")` is not flagged; a 4 KiB-aligned library, SVE2 from C, SVE from assembly, SME, a direct `libvulkan.so` dependency, a stored unaligned library and a non-arm64 ABI are each rejected).

## 4. Emulator test

The emulator's native bridge does not implement the instruction-set extensions the device build uses, so the same source was built with `-PxeniaBaselineCpu=true` (plain ARMv8.0), release variant, and installed with `adb install -r`. Guests are the files `scripts/smoke/make_synthetic_guest.py` writes: a PowerPC program that reports through the guest `sc` instruction (the core logs `Unhandled syscall <r0>!`) and then spins, disc images that hold it, an XEX2 header that carries only a title ID, and a text file. "Guest CPU" below is the share of one core used by the thread named `Guest CPU 0`, read with `top -H`.

| Step | Observation |
|---|---|
| Install, cold start, library | install succeeds; the library lists the fixtures in the app's games folder and in a folder picked through the system file picker |
| Launch `synthetic-guest.xex` from the app's games folder | log: `Unhandled syscall 5050!`, `Unhandled syscall 42!`; guest CPU 100 %; the Play screen shows `Running` |
| Launch `synthetic-disc.iso` from the app's games folder | same log lines; guest CPU 100 %; `Running` |
| Launch the same image from the picked folder | the storage provider opens the document; same log lines; guest CPU 100 %; `Running` |
| Launch `synthetic-titled-disc.iso` from the app's games folder, then from the picked folder | log: `Extracted title_id 45410968 from: <path>` (the real path, then `/proc/self/fd/<n>`), `Loading game config: <filesDir>/xenia/config/45410968.config.toml`, `Applied 1 game config override(s)`; then `Launching the title failed: the title's executable is missing or could not be loaded (status C0000225)`, as expected for a header with no image |
| Launch `synthetic-invalid.xex`, press Stop, launch `synthetic-guest.xex` | `Launching the title failed: the file is not a disc image, package or executable the emulator can launch (status C00000BB)`; the process ID is unchanged; the second launch reaches `Running` with guest CPU 100 % |
| Display-rate vote | `dumpsys SurfaceFlinger` shows the game surface with `requestedFrameRate: {60.00 Hz FrameRateCompatibility::Default ...}` |
| Pause: press Home | guest CPU 0.0 % four and eight seconds later |
| Resume: reopen the app | same process; guest CPU back at 100 % |
| Leave the Play destination, return | guest CPU 0.0 % on the Library screen; 100 % after returning |
| Rotate the display while the title runs, rotate back | same process; guest CPU stays near 100 %; the presenter logs a new swapchain each time (1968x1107, then 1744x981) |
| Stop a running title | the process ends and the app restarts into the library |
| Driver Manager, "Use and test" on the bundled Turnip driver | `Driver not loaded (driver library vulkan.ad08xx.so could not be loaded: dlopen failed: library "libcutils.so" not found: needed by /memfd:xenia_turnip_icd (deleted) in namespace clns-9); the device's own Vulkan driver stays in use` |
| Controller screen | remapping D-pad Up with an injected gamepad key (`KEYCODE_BUTTON_C`) shows the new key; Reset restores `KEYCODE_DPAD_UP` |
| Telemetry HUD on, title running | badge `SIMULATED DATA`; `No frames in the native telemetry ring yet` (the test program presents nothing) |

## 5. What the emulator test shows

- The app, the JNI bridges, the Rust runtime, the host layer and the patched core start, run and stop together in one process.
- The core's PowerPC translator, guest scheduler, memory setup and kernel entry path execute guest code and reach the kernel's system-call handler.
- A disc image is recognised, mounted and booted from a real path and from a Storage Access Framework descriptor, and the per-title preset is found for both.
- Pause, resume, stop, a refused file, rotation, the display-rate vote and the driver refusal behave as ADR-0011 states.

It does not show: any performance figure; behaviour of the Adreno 830 driver, of 16 KiB pages or of the Fold 7 CPU extensions at run time; thermal throttling; audio output; controller input reaching a guest; loading of a real XEX2 image, a content package or a title update; kernel imports; GPU draw calls. Section 8 covers the driver, the CPU extensions, thermal throttling and a real title for one phone and one title.

## 6. Not run

- The emulator test on a commit after `a2719fe`.
- On the phone: a second title; gameplay past the title's opening scene on commit `070c895`; controller input; a check of the audio output; a custom Vulkan driver; a 16 KiB kernel; the inner display.
- Stop while paused; a title that launches another title.
- `scripts/ci/audit-selftest.sh` as a script, Miri, and the APK determinism check.
- The Python pipeline tests on Linux.

## 7. Repeating the emulator test

```bash
python scripts/smoke/make_synthetic_guest.py <fixtures>
adb push <fixtures>/synthetic-guest.xex /sdcard/Android/data/com.xenia.fold7/files/games/
adb push <fixtures>/synthetic-disc.iso /sdcard/Android/data/com.xenia.fold7/files/games/
adb push <fixtures>/synthetic-titled-disc.iso /sdcard/Android/data/com.xenia.fold7/files/games/
adb push <fixtures>/synthetic-disc.iso /sdcard/<picked folder>/
adb push <fixtures>/synthetic-titled-disc.iso /sdcard/<picked folder>/
adb logcat -s xenia
```

Start the app once before pushing so its games folder exists, add the picked folder on the Library screen, press Rescan, and launch each entry. `adb shell top -H -b -n 1 -p $(adb shell pidof com.xenia.fold7)` shows the `Guest CPU 0` thread.

## 8. Phone test

One Galaxy Z Fold 7, release APK of section 3 unless a row names another build, installed with `adb install -r`. The title is the owner's disc image (title ID 4156084E) in the app's own games folder. Nothing was typed or tapped inside the title: every run is its opening scene, an in-engine sequence that loops, on the cover display.

| Item | Value |
|---|---|
| Phone | `SM-F966U`, Android 17 (API 37), 4 KiB pages (`getconf PAGESIZE` 4096), 11.1 GB RAM |
| Processor | 8 cores in two groups that each share one clock: cores 0 to 5 report `cpu_capacity` 765, cores 6 and 7 report 1024 |
| Vulkan driver | the phone's own Adreno 830 driver, device API 1.3.284 |
| Sampling | `/proc/<pid>/task/*/stat` and `schedstat` every 0.5 s over adb, `scaling_cur_freq` and `scaling_max_freq` per clock group, the skin temperature from `dumpsys thermalservice` (the HAL's current value), frame counts from the app's diagnostics export |

### 8.1 What works

| Step | Observation |
|---|---|
| Install, start, Library | the Library lists the disc image; in landscape the heading and the Folders card scroll away with the list, so the title's Launch button is reachable |
| Launch | the title boots and draws its opening scene through the system driver; the picture was inspected in a screenshot and shows the scene without corruption |
| Overlay | FPS, thermal tier, thermal headroom (0.80 when read), `System Vulkan driver`, page size `4096 B` |
| Thermal tiers | Cool to Warm 7.5 s after the first frame in each of two 6-minute runs (skin 39.0 and 39.2 C), then 24 FPS to the end of the run; Throttled (20 FPS) after repeated launches |
| Thread bins | `Cpus_allowed_list` reads `0-5` for the graphics command, frame limiter, audio worker and guest scheduler threads and `0-7` for the guest processor threads and the pipeline compilers; `setprop debug.xf7.thread_bins 0` returns the service threads to `0-7` within 7 s and `1` binds them again |
| Diagnostics export | the ZIP is written to the app's `files/diagnostics` folder; its session names `System Vulkan driver`, `Unverified` |
| Stop | the process ends and the app restarts into the Library |

The diagnostics export still writes placeholders for `device_model`, `title_id` and `verification_status`.

### 8.2 Before and after

Two 6-minute runs from a cool phone, the same scene, no input. "Before" is commit `4f460b6`; "after" is the thread bins with patches P17 and P18.

| | Before | After |
|---|---|---|
| Skin temperature at launch | 34.8 C | 35.1 C |
| Clock caps the system had in force at launch (cores 0 to 5 / 6 and 7) | 2400 / 2438 MHz | 2918 / 3283 MHz |
| Frame rate from 40 s to the end, in 20 s windows | 24.0 FPS in every window (Warm tier cap) | 24.0 FPS in every window (Warm tier cap) |
| Skin temperature at the end | 38.5 C, system status 0 | 40.6 C, system status 1 |
| Mean clock, cores 0 to 5 / 6 and 7 | 1696 / 2363 MHz | 1874 / 2879 MHz |
| Process CPU time (user + kernel, share of one core) | 143.2% + 41.7% | 149.7% + 37.2% |
| Busiest guest processor thread | 97.3% busy, on cores 6 and 7 in 96% of samples | 97.4% busy, 100% |
| Graphics command thread (user + kernel) | 3.6% + 27.4%, on cores 6 and 7 in 1% of samples | 3.2% + 27.2%, 0% |
| Log writer thread (kernel) | 4.1% | none recorded |

What this shows: the log writer's kernel time is gone (P18), and the frame rate is the same. What it does not show: a temperature difference between the builds. The "before" run began with the system already holding the clocks lower than in the "after" run, so the fast cores' mean clock was 2363 MHz against 2879 MHz and the phone ended cooler. The two runs are not comparable for temperature.

### 8.3 Thread bins on and off

One session of the "after" build, the same scene, ten alternating segments of 40 samples (about 24 s) each, five with the bins on and five off, switched with the debug property. Median and range of the five segments per side:

| | Bins on | Bins off |
|---|---|---|
| Busiest guest thread, busy | 97.5% (97.4 to 98.9) | 97.5% (97.4 to 98.9) |
| Busiest guest thread, on cores 6 and 7 | 100% (100 to 100) | 100% (100 to 100) |
| Busiest guest thread, waiting for a core | 0.2 ms/s (0.0 to 1.2) | 0.4 ms/s (0.2 to 0.5) |
| Graphics command thread, kernel time | 27.2% (26.2 to 27.5) | 27.3% (26.3 to 27.6) |
| Graphics command thread, on cores 6 and 7 | 0% (0 to 0) | 0% (0 to 0) |
| Graphics command thread, waiting for a core | 1.6 ms/s (1.0 to 1.8) | 1.4 ms/s (1.3 to 2.6) |
| Process CPU time | 153.7% (151.2 to 154.6) | 153.3% (150.2 to 154.4) |
| Mean clock, cores 0 to 5 | 1605 MHz (1568 to 1675) | 1548 MHz (1464 to 1660) |

Every range overlaps: in this scene the bins make no measurable difference. With the bins off the kernel already keeps the graphics command thread on cores 0 to 5 and the busiest guest thread on cores 6 and 7. The frame rate was at the Warm tier's 24 FPS cap throughout, so it could not differ.

### 8.4 The graphics thread's wait loop

A diagnostic build (not one of the APKs in section 3) counted what the loop of patch P17 does each second in the same scene: 25 to 27 stalls (one a frame), 4,650 to 4,960 spin iterations, 35 to 49 timed waits, no `sched_yield`, and no stall in which the guest was waiting on a held signal or an occlusion report. Without P17 the same 25 stalls could make up to 12,500 `sched_yield` calls a second (est.: 25 stalls times the loop's limit of 500). The thread's kernel time (27% of a core) is the same with and without P17, so in this scene it is spent in the driver and the kernel on real work, not in the wait loop.

### 8.5 Heat

Six launches inside 65 minutes, the last three inside 15, took the skin temperature to 44.7 C (system status 3); the system then capped the clocks as low as 960 / 1017 MHz and the title ran at 19.7 FPS in the Throttled tier. A single run from a cool phone settled between 38.5 and 40.6 C.

In both runs of 8.2 the busiest guest thread is busy about 97% of the time at 24 FPS, at a mean clock of 2363 MHz in one and 2879 MHz in the other, so its load in this scene does not follow the frame rate. Whether the Warm tier's 24 FPS cap lowers the temperature in this scene, and whether the title would hold 30 FPS without it, was not tested.

### 8.6 An earlier scene

The same title was sampled on commit `4f460b6` in a later scene (a guest dialog over a 3D view): 30.0 FPS for a 30 s sample on a cool phone, then 24 and 20 FPS as the tiers rose. There the graphics command thread spent 68% to 82% of a core in the kernel and ran on cores 6 and 7. That scene was not reached again on commit `070c895`, so what the thread bins and P17 do in it is unmeasured.

### 8.7 What a frame-rate cap changes

Two sessions of a measurement build (commit `0fd8974` plus a debug property that switches the cap; not one of the APKs in section 3), the same scene, no input. Each session starts with 100 s under the governor's own cap and then alternates eight 80 s segments between a cap and no cap, switched with the property. Samples every 2 s; the frame rate is from the app's diagnostics export in 20 s windows; the temperature is the mean of the last 30 s of a segment. In both sessions Warm entered at 39.0 C and capped at 24 FPS.

| | 24 FPS cap | No cap | 30 FPS cap | No cap |
|---|---|---|---|---|
| Session | first | first | second | second |
| Frame rate in whole windows | 24.0 FPS | 59.4 to 60.1 FPS | 30.0 FPS | 59.6 to 60.0 FPS |
| Process CPU time per segment (share of one core) | 153.7, 154.7, 152.3, 153.3% | 191.7, 184.8, 188.6, 192.7% | 160.2, 162.1, 162.1, 162.6% | 191.1, 191.3, 192.2, 192.7% |
| Skin temperature per segment, in order | 38.50, 38.50, 40.25, 40.26 C | 38.80, 39.75, 40.50, 40.60 C | 42.55, 42.69, 42.96, 42.75 C | 42.91, 42.98, 42.89, 42.97 C |
| Change at a switch, counted as cap off minus cap on (7 switches) | median 0.30 C, -0.50 to +1.25 | | median 0.22 C, -0.07 to +0.36 | |
| System thermal status | 0, then 1 from the fourth segment | | 2 throughout | |

What this shows: without a cap the opening scene runs at 60 FPS; a cap removes 29 (30 FPS) to 37 (24 FPS) points of process CPU on average and a few tenths of a degree, inside 20 to 30 s of the switch. What it does not show: a cap's effect in a scene whose load follows the frame rate, or the effect of a 20 FPS cap, which was not run. The first session also drifted from 38.5 to 40.6 C over 13 minutes and rose 1.3 C in 30 s inside one uncapped segment for a reason the samples do not show, so single switches scatter widely and the median is the figure used. The second session began on a phone still warm from the first (37.9 C at launch, 42.2 C at the boot peak).

The thresholds in `adpf_governor` are derived from these runs (W22, [ADR-0015](adr/0015-measured-thermal-thresholds-and-two-prime-cores.md)).

## 9. Prototype play capture, 2026-12

A diagnosis of one play session, not a test of a fix. On 2026-12-24 the phone of section 8 ran a debug build with the core linked, from the working tree of branch `fable/m5-perf-60fps`; the capture does not record which APK (no hash). The owner played title 4156084E with input, so this is not the opening scene of section 8, and what was on screen was not recorded. The raw files are on the owner's build machine, not in the repository: `logcat.txt` (23:26:32 to 23:42:39), `samples.txt` (written by `sampler.sh`, 60 samples about 2.4 s apart, 23:27:40 to 23:30:04), and the emulator's `config.toml`. Output of the per-thread script (`threads.sh`) was not saved, so no per-thread CPU figure for the play itself exists.

| Item | Value | Source |
|---|---|---|
| Profile in force | `framerate_limit = 0`, `occlusion_query = "strict"`, `guest_display_refresh_cap = true`, `vulkan_mid_frame_submission_draws = 1312`; no per-title profile for 4156084E existed yet | `config.toml` |
| Power | plugged in, battery 100%, full, not charging, in all 8 charging-state updates (23:26:33 to 23:40:40) | logcat, `ChargingInfoManager` |
| Play window | the app's log runs from 23:30:25.696 (frame 4531, swapchain created) to 23:39:15.043 (frame 10403): 5,872 frames in 529 s, a mean of 11.1 per second including loading and the waits below | logcat, `xenia` tag |
| Pipeline waits | 10 `Awaited real pipeline ... (occlusion query)` lines, all in the play window: 65.30 to 855.54 ms, median 429.31 ms, 4,290 ms in total; 9 of the 10 are 180 ms or longer | logcat |
| Pipelines | 62 `Pipeline created`, 25 `Draw skipped, pipeline not ready yet`, 12 vertex-shader interpreter stand-ins | logcat |
| System thermal status | 1 at 23:29:00, 2 at 23:29:12, 3 at 23:35:50, 2 at 23:40:19 (after the play window), then 1 and 2 alternating to the end | logcat, `ThermalStatusRestriction` |
| Temperatures during play | skin 40.4 to 45.2 C, application processor 46.3 to 52.6 C (`thermal_core`, about once a second) | logcat |
| CPU cap | the system's thermal service lowered its `CPUMaxFreq` request from 3072000 kHz (23:30:29) step by step to 1689600 (23:30:46), then alternated between 1401600 and 1200000 from 23:31:06 to 23:34:42 and again at 23:39:21 to 23:39:26, and released it at 23:40:19; the log does not name the cores it applies to | logcat, `limitCPUFreq` and `HYPER-HAL` |
| Sampler window (before play) | the app was almost idle: from cumulative CPU time in `top`, the graphics command thread used 0.5% of a core and `Guest CPU 0` 0.6%; GPU busy 0 to 12% (one reading of 41%) at 160 to 222 MHz of 1200 MHz; `scaling_max_freq` fell to 2227 MHz (cores 0 to 5) and 2246 MHz (cores 6 and 7) at 23:29:15; system status 2, then 1 from 23:29:01 to 23:29:11, then 2 | `samples.txt` |

**What the waits are.** The text "occlusion query" in these lines is the reason the draw waited for its pipeline to finish compiling, not a wait for a query result. A draw whose pipeline is not ready is skipped, unless it falls inside an occlusion-query measurement; then it waits (`gpu/async_pipeline.h:136`, `gpu/vulkan/vulkan_command_processor.cc:3748`, `skip_allowed = !active_segment_.report_measuring() || viz_survey`). A measurement opens for every occlusion report in the `strict`, `fast` and `fast-alt` modes; only `fake` opens none (`gpu/pm4_command_processor_implement.h:1370`, `gpu/command_processor.cc:1490`).

**Against 8.4.** Section 8.4 found no stall in which the guest waited on an occlusion report. That count was of the graphics thread's idle loop (patch P17): the guest waiting for a report's result, which happens only in `strict` mode. The waits here are a different thing: a draw waiting for a pipeline that is still compiling, which 8.4 did not count. They came in scenes reached by playing, while 8.4 measured the looping opening scene with a different build. Both findings hold.

**Not shown.** Which thread limited the frame rate during play, the per-thread CPU load, the GPU load during play, and whether any change to the profile helps. The profile `games/4156084E.toml` (`occlusion_query = "fast"`, `framerate_limit = 30`) was written from this capture and has not been run on the phone. `fast` stops the guest waiting on query results; it does not remove the pipeline-compile waits above, which only `fake` would, at the cost of effects that depend on occlusion results.

