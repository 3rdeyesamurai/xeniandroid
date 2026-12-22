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

