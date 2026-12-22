# M4 Verification Record

- **Date:** 2026-12-21
- **Code:** branch `fable/m4-core-integration`, commit `a2719fe` (later commits on the branch change documentation only)
- **Upstream:** `has207/xenia-edge` at `8f8d7a3c70a388715e58161fdddbc98f921d0b8a` with the patch queue in `third_party/patches/xenia/` (tree `a25906258e497342f0b4f5048e34052e29dce582`)

**Scope.** Everything below ran on the build host or in the Android emulator. Nothing ran on a Galaxy Z Fold 7 or on any phone, and no retail game ran. Framerate, thermal behaviour, the Adreno driver and 16 KiB pages at run time are unverified on the device; the procedure for that is `docs/operations/fold7-sideload-verification.md`.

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
| Rust tests | `cargo test --workspace --locked` | 75 passed, 0 failed, 12 crates |
| Kotlin unit tests | `gradlew :app:testDebugUnitTest` | 31 suites, 316 tests, 0 failures, 0 errors, 0 skipped |
| Python pipeline tests | `python -m pytest` in `tools/data-pipeline` (Windows) | 56 passed, 2 skipped, 4 failed |
| Bridge size gate | `scripts/ci/check-bridge-loc.sh` | ok: 11 bridge files, all under 200 lines |
| Page-size gate | `scripts/ci/check-no-4kb-hardcode.sh` | ok: no hardcoded 4 KiB constants |
| Unsafe gate | `scripts/ci/check-unsafe-safety.sh` | ok: 12 crate roots, every `unsafe` block has its `// SAFETY:` line |
| Patch queue | apply `p*.patch` in file-name order to the pinned commit in a scratch index, then `git write-tree` | `a25906258e497342f0b4f5048e34052e29dce582` |
| Build with the core | `gradlew :app:testDebugUnitTest :app:assembleDebug :app:assembleRelease -PxeniaUpstreamDir=<upstream> -PxeniaUpstreamBuildDir=<build tree> -PxeniaCmakeVersion=3.31.6 -PxeniaSideloadSigning=true` | BUILD SUCCESSFUL |
| Build without the core | `gradlew :app:assembleDebug -PxeniaCmakeVersion=3.31.6` | BUILD SUCCESSFUL; `libxenia_android_core.so` is 2,572,712 bytes (the stub host) |

The four failing Python tests are in `tests/test_pgo_pipeline.py`. Each writes a `#!/usr/bin/env python3` stub and executes it as a program, which Windows refuses (`WinError 193`). They were not run on Linux.

## 3. Device APKs

Built from the commit above for the Fold 7 CPU baseline.

| File | Bytes | SHA-256 |
|---|---|---|
| release, signed for sideloading | 36,104,066 | `59a92760e310791f8cf15d1d26904a286a4ac84c4a900c0c0f88213bb3e74476` |
| debug | 52,335,375 | `b927bf0d8a0b8256ec637604f1450d78097c0c39447eb1fafcfc0664f80cd1e6` |

| Check | Command | Result (both APKs unless noted) |
|---|---|---|
| APK audit | `scripts/ci/apk_audit.py <apk>` | 0 violations |
| 16 KiB ELF alignment | `scripts/ci/check-elf-16kb.sh <apk>` | 0 violations; every `PT_LOAD` segment of `libxenia_android_core.so` is aligned to 0x4000 |
| No direct Vulkan link | `scripts/ci/check-no-libvulkan.sh <apk>` | 0 violations; `DT_NEEDED` is `libaaudio.so`, `libandroid.so`, `liblog.so`, `libdl.so`, `libm.so`, `libnativewindow.so`, `libc++_shared.so`, `libc.so` |
| No SVE | part of the APK audit | release: 2,212,203 instructions scanned; debug: 2,376,892; 0 SVE, SVE2 or SME; 4 literal-pool data words on the audit's allow list |
| Permissions | `scripts/ci/check-no-internet-perm.sh <apk>` | no `INTERNET`, no `MANAGE_EXTERNAL_STORAGE`; the one `uses-permission` entry is the app's own `DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION` |
| Audio API | `scripts/ci/check-no-audiotrack.sh <apk>` | 0 `android.media.AudioTrack` references |
| Signature (release) | `apksigner verify --verbose --print-certs` | verifies with APK Signature Scheme v2; certificate `CN=Android Debug`, the build machine's debug key |
| Manifest (release) | `aapt2 dump badging` | `com.xenia.fold7`, `versionCode 1`, `versionName 0.1.0-m0`, target SDK 36, `arm64-v8a` |

The release `libxenia_android_core.so` is 23,680,896 bytes and exports 79 functions, 29 of them JNI entry points. As a control that this is the device build and not the emulator test build, its disassembly holds 1,728 RCPC load instructions (`ldapr` family) and 1,652 LSE atomic instructions; the emulator test library holds 0 and 26.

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

It does not show: any performance figure; behaviour of the Adreno 830 driver, of 16 KiB pages or of the Fold 7 CPU extensions at run time; thermal throttling; audio output; controller input reaching a guest; loading of a real XEX2 image, a content package or a title update; kernel imports; GPU draw calls.

## 6. Not run

- Anything on a Galaxy Z Fold 7, and any retail game.
- Stop while paused; a title that launches another title; a guest dialog; a thermal tier change.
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
