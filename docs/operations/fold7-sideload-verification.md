# Galaxy Z Fold 7 — On-Device Sideload & Verification Procedure

- **Audience:** the device owner with a physical Samsung Galaxy Z Fold 7 and a USB-C cable.
- **Build identity:** package `com.xenia.fold7`, `versionName 0.1.0-m0`, `versionCode 1`.
- **Companion docs:** [telemetry-observability-runbook.md](telemetry-observability-runbook.md) (what to do with the evidence), [../architecture/m4-verification.md](../architecture/m4-verification.md) (what was run on the build host and the Android emulator, with commands and results) and `scripts/ops/adb-collect-diagnostics.sh` (evidence collector).
- **Honesty rule (AGENTS.md §7):** this document is a procedure. "Expected" means what the code says a healthy run looks like; the device decides. The build host and emulator results are in [m4-verification.md](../architecture/m4-verification.md). Every other item is unverified on device until you record a *Pass* in the sign-off table (§9) with attached evidence, and no performance or framerate statement can come from anywhere but your own recorded run.

---

## 1. Build identity (from the code)

| Fact | Value | Source |
|---|---|---|
| applicationId / namespace | `com.xenia.fold7` | `app/build.gradle.kts` |
| Launcher activity | `com.xenia.fold7.MainActivity` (exported, MAIN/LAUNCHER) | `app/src/main/AndroidManifest.xml` |
| Application class | `com.xenia.fold7.XeniaApplication` | manifest |
| minSdk / targetSdk / compileSdk | 35 / 36 / 36 (minSdk 35 is Android 15; targetSdk 36 is Android 16) | `aapt2 dump badging` on the built APK |
| ABI | `arm64-v8a` only | `abiFilters`, APK `lib/arm64-v8a/` |
| Native libs in the APK | `libxenia_android_core.so`, `libandroidx.graphics.path.so`. The core library links the C++ runtime statically (`-DANDROID_STL=c++_static`), so the APK holds no `libc++_shared.so`. | `unzip -l` |
| Native packaging | `useLegacyPackaging = true` (`extractNativeLibs=true`, .so entries DEFLATED; the ELF `PT_LOAD` alignment of `0x4000` is the binding 16 KiB check) | `app/build.gradle.kts`, ADR-0007 |
| Variants | `debug`: debuggable, debug-signed, Rust runtime from the unoptimized `debug` profile and the host glue compiled without optimization (only the upstream archives are optimized). `release`: not debuggable, Rust `release-fat-fallback` profile and an optimized host. **Judge framerate on `release` only.** | `app/build.gradle.kts`, [ADR-0011](../architecture/adr/0011-emulator-host-and-vulkan-loader-baseline.md) |
| Debug APK path | `app/build/outputs/apk/debug/app-debug.apk` | Gradle default |
| Release APK path | With `-PxeniaSideloadSigning=true`: `app/build/outputs/apk/release/app-release.apk`, signed with the build machine's Android debug key (APK Signature Scheme v2, certificate `CN=Android Debug`). Without the switch the output is `app-release-unsigned.apk`, which Android refuses to install (ADR-0010). Never distribute the debug-key build. | `app/build.gradle.kts` |
| Emulator core | Linked only when the build gets `-PxeniaUpstreamDir=<patched xenia-edge checkout>` (see §4). Without it the library builds with `host/host_stub.cc`: every host call returns `XE_STATUS_CORE_NOT_LINKED` (-18) and the app says the core is not linked. | `emulator-core/src/main/cpp/CMakeLists.txt` |
| Permissions | no `INTERNET`, no `MANAGE_EXTERNAL_STORAGE` (CI gate NFR-14). Storage is the app's own `Android/data/com.xenia.fold7/` folders plus Storage Access Framework (SAF) tree grants. | manifest, `check-no-internet-perm.sh` |
| Backup | `allowBackup=false`, cloud-backup and device-transfer excluded | `data_extraction_rules.xml` |
| Bundled driver | `assets/drivers/turnip-a8xx-pinned.zip` (SHA-256 `27e400a39cae06ac22695d74b837449868f712c679662c5793776bd575eca3bd`) containing `vulkan.ad08xx.so` + `meta.json`; manifest id `turnip-a8xx-v26.0.0-rc08` (Mesa Turnip A8xx, Vulkan 1.4.335). It is a Mesa HAL module that cannot be used without a hooked loader; the build does not include one (V2). | `assets/drivers/driver-manifest.json` |
| Bundled profiles | base profile `assets/profiles/xenia-canary.config.toml`; per-title presets `assets/profiles/games/<TITLEID>.toml` (settings, not test results) | `assets/profiles/` |
| App screens (bottom bar / rail order) | Library, Drivers, Thermal, Controller, Play | `ui/AppDestination.kt` |

The **debug** build's `debuggable=true` flag lets the collector use `run-as` to read the extracted driver files and `/proc/<pid>/maps`. The **release** build is not debuggable: the `run-as`-based checks report "not available", which is expected, not a failure.

## 2. What this build does (read before you start)

| Area | What the code does | Consequence on the device |
|---|---|---|
| Game launch | `xe_rt_launch_title` passes the title to the emulator host, which starts the Xenia core on its own thread. One title runs per process: after a title has started, Stop restarts the app's process. | A title reaches Booting, then Running or Failed with a readable reason. A guest that never presents a frame shows no frames in the HUD. |
| Frame telemetry | The host reports window averages (about twice a second) through `xe_rt_on_frame_presented`; the ring gets one record per report. | The HUD fills while a title presents frames. The ring is not per-frame data: percentiles taken from an export are percentiles of 500 ms averages. |
| Thermal governor | The host polls thermal headroom every 500 ms while a title runs. The governor's base target is 60 fps; tier 1 targets `min(base, 30)`, tier 2 `min(base, 20)`. The host applies the target to the frame limit only while the tier is above Cool. | Tier changes need real heat, which only the device can produce. |
| Signal handler | `xe_exc_install_trampoline` / `xe_exc_bind_writewatch` are exported by `libxenia_android_core.so`, but no host code or upstream patch installs them. | The `CR-B1` fix is verifiable **statically** (struct layout asserts, exported symbols) and as "no crash on device"; live handler behaviour **cannot be exercised** (V3c). |
| Vulkan | The core uses the Android system loader, opened at run time by the Rust runtime (`dlopen("libvulkan.so")`; it is never a `DT_NEEDED` entry). A driver package is used only if it loads and exports `vkGetInstanceProcAddr`; otherwise it is refused with a reason and the system loader stays in use. | The bundled Turnip package is refused (V2). |
| `TU_DEBUG=sysmem` | `xe_rt_init` exports it into the process environment once, when the stored toggle is on. A change on the Drivers screen therefore applies at the next app start. | The variable is set for the process; whether the device's own Vulkan driver reads it is not known (V2b). |
| Audio | AAudio only, fed from the Rust ring; the audio driver class is in the host. XMA decoding is upstream FFmpeg. | Audio quality is judged by ear on the device. The Thermal screen's "AAudio" line is fixed text, not a live reading. |
| Input | Physical gamepads only (USB or Bluetooth). No on-screen touch controller, no rumble. | A gamepad is needed, also to answer guest dialogs (message boxes, storage device selector, sign-in), which draw over the game and take no touch input. |
| Logging | The app has no `Log.*` calls and defines no logcat tags. Where the emulator core writes its log is not verified. | Read success from UI state and files; failure evidence comes from system tags (`linker`, `libc`, `DEBUG`, `AndroidRuntime`, `auditd`/`avc`). Silence in logcat is not proof of success. |

## 3. Prerequisites

### 3.1 Host

You need `adb` (platform-tools), `bash` and `python3`. The APK audit also needs the NDK r29 LLVM tools (`ANDROID_NDK_ROOT`), `aapt2` and `zipalign` from SDK build-tools; `scripts/ci/toolchain-env.sh` (installed as `$XENIA_TOOLCHAINS/env.sh`, default `/workspace/toolchains`) exports all of them on the repo's pinned toolchain box.

```bash
. /workspace/toolchains/env.sh          # on the pinned toolchain box; elsewhere install platform-tools, NDK r29 and build-tools yourself
adb version
```

You also need the APK on the machine that has the USB cable.

### 3.2 Device (Galaxy Z Fold 7)

1. **Developer options:** Settings → About phone → Software information → tap *Build number* 7×. Then Settings → Developer options → enable **USB debugging**.
2. Connect the USB-C cable; on the phone accept **Allow USB debugging?** (tick *Always allow from this computer* if it is your own machine).
3. Samsung gotcha (not repo-verified): if `adb devices` shows `unauthorized`/`offline`, or the install is refused, check **Settings → Security and privacy → Auto Blocker** (it can block USB commands and unknown-source installs) and **Play Protect** prompts. Turn Auto Blocker off for the session and note it in the sign-off sheet.
4. Charge ≥ 50 %, unlock the screen for the first launch, keep the device cool (this is the baseline for thermal observations).
5. A gamepad (USB-C or Bluetooth) for V6 and V8.

### 3.3 Preflight device facts (P1–P4)

Run these and record the output; they are the baseline for everything else.

```bash
adb devices                                          # expect: <serial>  device     (not unauthorized/offline)
adb shell getprop ro.product.manufacturer            # expect: samsung
adb shell getprop ro.product.model                   # record (recorded, not asserted by the repo)
adb shell getprop ro.product.device                  # record
adb shell getprop ro.hardware                        # record (Qualcomm platform string)
adb shell getprop ro.board.platform                  # record
adb shell getprop ro.build.version.release           # expect: 15 or later (the verified Fold 7 reports 17)
adb shell getprop ro.build.version.sdk               # expect: >= 35 (minSdk is 35; 35 = Android 15, 36 = Android 16, 37 = Android 17)
adb shell getprop ro.product.cpu.abilist             # expect: contains arm64-v8a
adb shell getconf PAGESIZE                           # record: 4096 on the verified Fold 7 (4 KiB kernel); 16384 on a 16 KiB kernel
adb shell getprop ro.hardware.vulkan                 # record (Adreno system Vulkan driver name)
```

| ID | Check | Healthy | Failure / stop signal |
|---|---|---|---|
| P1 | `adb devices` | one line ending `device` | `unauthorized` → unlock + accept prompt; `offline` → replug / `adb kill-server`; empty → cable/USB mode/driver |
| P2 | `ro.build.version.sdk` | ≥ 35 | < 35 → install fails with `INSTALL_FAILED_OLDER_SDK`; stop |
| P3 | `ro.product.cpu.abilist` | includes `arm64-v8a` | missing → `INSTALL_FAILED_NO_MATCHING_ABIS`; stop |
| P4 | `getconf PAGESIZE` | `4096` or `16384`, recorded | The build loads on both because every ELF segment is 16 KiB aligned. The value is the baseline that V1 compares against |

The target facts (Snapdragon 8 Elite, Adreno 830, Android 15 or later) are *project assumptions* (AGENTS.md §1); P1–P4 are how you find out whether this particular unit matches. The Fold 7 the build was run on is an `SM-F966U` on Android 17 (API 37) with a 4 KiB kernel page size.

## 4. Build and audit the APK (host, before touching the phone)

**Build.** The core is compiled from a patched upstream checkout that is not part of this repository. Prepare it as described in [third_party/patches/xenia/README.md](../../third_party/patches/xenia/README.md) (clone `has207/xenia-edge`, check out `8f8d7a3c70a388715e58161fdddbc98f921d0b8a`, update submodules, apply `p*.patch` in file-name order). Compare the resulting tree hash with the one that README records. The hash changes whenever the patch queue changes, so it is not copied here. Then, from the repo root:

```bash
# optimized build for the Fold 7, sideloadable with the machine's debug key (judge framerate on this one)
./gradlew :app:assembleRelease -PxeniaUpstreamDir=<patched upstream dir> -PxeniaUpstreamBuildDir=<build dir for the upstream archives> \
  -PxeniaCmakeVersion=3.31.6 -PxeniaSideloadSigning=true
# development build
./gradlew :app:assembleDebug -PxeniaUpstreamDir=<patched upstream dir> -PxeniaUpstreamBuildDir=<build dir> -PxeniaCmakeVersion=3.31.6
```

`-PxeniaUpstreamBuildDir` is reused when it exists, so keep one directory per CPU baseline. **Never pass `-PxeniaBaselineCpu=true` for a device build:** it compiles for plain ARMv8.0 so that the Android emulator's translator can run it, and it is not the performance build. `-PxeniaReleaseProfile=cross-lto` is an optional release profile (default `fat-fallback`). The build host and toolchain versions are listed in [m4-verification.md](../architecture/m4-verification.md).

**Audit** (the same gates CI runs; they do not touch the device):

```bash
APK=app/build/outputs/apk/release/app-release.apk       # or .../debug/app-debug.apk
python3 scripts/ci/apk_audit.py --legacy-packaging "$APK"    # C4 16 KiB ELF, C5 zero SVE, C6 no libvulkan, APK packaging
scripts/ci/check-no-internet-perm.sh "$APK"                 # no INTERNET / MANAGE_EXTERNAL_STORAGE in the merged manifest
scripts/ci/check-no-audiotrack.sh "$APK"                    # no android.media.AudioTrack in classes*.dex
"$ANDROID_ZIPALIGN" -c -P 16 -v 4 "$APK" | tail -1          # expect: Verification successful
aapt2 dump badging "$APK" | grep -E "^package|minSdkVersion|targetSdkVersion|native-code"
sha256sum "$APK"                                            # record: ties the sign-off sheet to one exact APK
```

`scripts/ci/check-elf-16kb.sh`, `check-zero-sve.sh` and `check-no-libvulkan.sh` run one gate of `apk_audit.py` each. Each gate script exits 0 for pass, 1 for fail, 2 for a usage or tool error, 3 for skip.

Expected: every `libxenia_android_core.so` `PT_LOAD` line reads `align=0x4000,...`, `NEEDED` contains no `libvulkan.so`, zero SVE/SVE2/SME instructions, `0 violation(s)`, `zipalign` reports `Verification successful`. `aapt2` shows `package: name='com.xenia.fold7'`, `minSdkVersion:'35'`, `targetSdkVersion:'36'`, `native-code: 'arm64-v8a'`. With the core linked, the dynamic dependencies of `libxenia_android_core.so` are `libaaudio.so`, `libandroid.so`, `liblog.so`, `libdl.so`, `libm.so`, `libnativewindow.so` and `libc.so`; there is no `libc++_shared.so`.

| ID | Check | Healthy | Failure |
|---|---|---|---|
| P5 | `apk_audit.py --legacy-packaging` | `0 violation(s)` | any `FAIL [C4]` (alignment < 0x4000) → do **not** sideload; the app would not be 16 KiB-safe |
| P6 | `zipalign -c -P 16 -v 4` | `Verification successful` | anything else → rebuild |
| P7 | APK SHA-256 recorded | hash written in the sign-off sheet | — |

## 5. Install and first launch

```bash
adb install -r "$APK"                 # -r reinstall keeping data; prints: Success
adb shell pm list packages com.xenia.fold7     # expect: package:com.xenia.fold7
adb shell dumpsys package com.xenia.fold7 | grep -E "versionName|versionCode|flags=|requested permissions" -A3 | head -20
adb logcat -b all -c                  # (or: scripts/ops/adb-collect-diagnostics.sh --clear-logcat) start from a clean log
adb shell am start -n com.xenia.fold7/.MainActivity     # Status: ok
adb shell pidof com.xenia.fold7       # expect: a pid (process is alive)
```

**A build signed with a different key.** Android refuses to update an installed build whose signing key differs (`INSTALL_FAILED_UPDATE_INCOMPATIBLE`). Uninstall it first:

```bash
adb pull /sdcard/Android/data/com.xenia.fold7/files/games/ ./games-backup/   # uninstalling deletes the app's data, including this folder
adb uninstall com.xenia.fold7
```

The uninstall deletes everything the app owns: `files/` (presets, drivers, driver registry), `cache/`, the games folder under `Android/data/com.xenia.fold7/files/games/` and exported diagnostics ZIPs. Move game files and ZIPs out before uninstalling.

| ID | Check | Healthy | Failure / rollback signal |
|---|---|---|---|
| I1 | `adb install` | `Success` | `INSTALL_FAILED_*` (see P2/P3; `INSTALL_FAILED_UPDATE_INCOMPATIBLE` → uninstall as above); on Samsung also Auto Blocker/Play Protect. Nothing was installed, nothing to roll back |
| I2 | App opens to **Library** with a dark theme; bottom bar (Cover, compact) or rail (inner screen) shows Library, Drivers, Thermal, Controller, Play | UI renders, no crash dialog | "Xenia Fold 7 keeps stopping" / `AndroidRuntime` `FATAL EXCEPTION` / `Fatal signal` in `adb logcat -b crash -d` → capture with the collector, then roll back (§10). A release build whose native library fails to load shows "The emulator library could not be loaded" instead of the app |
| I3 | Requested permissions | no `INTERNET`, no `MANAGE_EXTERNAL_STORAGE` (only the androidx `…DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION`) | any of the two banned permissions → stop and report |

Take a baseline evidence bundle now (`scripts/ops/adb-collect-diagnostics.sh -o ./xf7-evidence`) before running scenarios; keep it as "baseline". The collector needs only `adb` and bash; see §7.

## 6. Scenarios and evidence workflow

For **each** scenario V1–V9: (1) `scripts/ops/adb-collect-diagnostics.sh --clear-logcat`, (2) perform the scenario on the device, (3) run `scripts/ops/adb-collect-diagnostics.sh -o ./xf7-evidence/<scenario-id> --tar`, (4) read `SUMMARY.txt` then the files named below, (5) record Pass/Fail/Blocked in §9. Screenshots: `adb exec-out screencap -p > V1-card.png`.

Useful global filters (the collector writes these for you under `logcat/`):

```bash
adb logcat -d -v threadtime | grep -E "avc: +denied"                                  # SELinux denials (any app)
adb logcat -d -v threadtime | grep -E "avc: +denied" | grep -E "com\.xenia\.fold7|memfd|vulkan\.ad08xx|untrusted_app"   # app-related
adb logcat -b crash -d -v threadtime                                                   # crash buffer
adb logcat -d -v threadtime | grep -iE "xenia|adreno|vulkan|avc"                       # the four keywords from the brief
```

---

## V1 — Page-size runtime (Thermal screen "Native runtime" card)

**Why it needs a device:** host CI proves ELF alignment and the Rust `host_page_size()` logic; only the device proves the kernel page size and that the shipped `.so` files load on it. The `PT_LOAD` alignment of `0x4000` lets the same APK load on 4 KiB and 16 KiB kernels.

**Steps**
1. Record P4 (`getconf PAGESIZE`).
2. In the app open **Thermal** (third destination). Scroll to the **Native runtime** card (the last card).
3. Wait for "Checking native runtime…" to resolve, then read the card.
4. Tap **Export diagnostics ZIP** and read the status line under the button (details in the telemetry runbook).

**Expected healthy (strings are exact from `PerformanceScreen.kt` / `NativeRuntimeProbe.kt` / `NativeDiagnosticsViewModel.kt`):**
- `Linked: Kotlin → JNI → Rust`
- banner line (monospace): `hello_from_rust: xenia-android-runtime (M1)`
- `Host page size: <N> B` ← **N must equal the `getconf PAGESIZE` value from P4** (4096 B on the verified Fold 7)
- `Telemetry ring header: 192 B` and `Telemetry slot: 64 B`
- **no** red `Warning: …` lines
- `Runtime: initialised`
- `ADPF: no frames yet (start a title)` before any title has presented a frame (after one has: `ADPF: target <N> FPS, thermal tier T<n> (latest native slot)`), and the fixed text `AAudio: not exposed by the native JNI facade in this build`
- after Export: `Diagnostics saved to /storage/emulated/0/Android/data/com.xenia.fold7/files/diagnostics/xenia-diagnostics-<epoch-ms>.zip`

**Caution:** the probe's warning list accepts 4096, 16384 *and* 65536 as "allowed" page sizes, so a reading of any of them shows **no warning**. Pass requires reading the value yourself and matching it to P4.

**Failure / rollback signals**
| Signal | Meaning |
|---|---|
| `Native runtime not linked` + reason `UnsatisfiedLinkError…` | `libxenia_android_core.so` did not load. Check `logcat/filtered-crash-linker.txt` for `linker`/`dlopen failed` (alignment / ABI). **Fail** |
| `Host page size` differs from P4 | the runtime and the kernel disagree. Record **Fail (page size ≠ P4)** |
| `Warning: telemetry slot is … B, contract says 64 B` or `ring header … expected 192 B` | native/contract mismatch. **Fail** |
| `Runtime: init failed (<STATUS>)` | `xe_rt_init` returned an error status (see §8 status table). **Fail** |
| Android shows an "app isn't 16 KB compatible" style dialog or the process dies at launch | packaging/alignment problem. Capture bundle, **uninstall** (§10) |

**Evidence:** screenshot of the card, `SUMMARY.txt` (`getconf_PAGESIZE`), `diagnostics/xenia-diagnostics-*.zip` → `runtime_info.txt` must contain `host_page_size_bytes=<N>` with the same N.

---

## V2 — Vulkan driver in use and the bundled Turnip package (refusal)

**What the code does.** The emulator core takes its Vulkan loader handle from the Rust runtime (`xe_vulkan_get_injected_handle()`, upstream patch P1): the opened driver package when `xe_turnip_open_vulkan` succeeded, otherwise the Android system loader. **Use and test** calls `xe_turnip_open_vulkan` (`turnip_loader::dlopen_turnip_library_with_dir`, Android path): it reads the extracted `vulkan.ad08xx.so`, validates ELF64/AArch64, copies it into a sealed `memfd`, builds an isolated linker namespace whose parent is `sphal`, calls `android_dlopen_ext` (retrying with the `memfd` alone if the namespace load fails) and requires `dlsym("vkGetInstanceProcAddr")` to resolve. The bundled package is a Mesa HAL module that exports only `HMI`, and the hooked loader it needs (libadrenotools) is not part of this build. The expected result is therefore a **refusal with a reason**, and the device's own Vulkan driver stays in use. If the linker rejects the library earlier, the reason is the linker's own message (for example an unreachable `libcutils.so`).

**Where the files live (`AppContainer` → `filesDir/drivers`, native extract root; id from `user-turnip-<first 12 hex of ZIP SHA-256>`):** `/data/data/com.xenia.fold7/files/drivers/user-turnip-27e400a39cae/vulkan.ad08xx.so` plus `.driver-registry.json` in `files/drivers/`. Confirm the exact directory name with the `ls` below instead of trusting this derivation.

**Steps**
1. Open **Drivers**. The first card reads **Vulkan driver in use** and says titles run on the device's own driver unless a driver below loads. A row for the bundled driver appears (display name from the manifest: "Mesa Turnip A8xx (v26.0.0-rc08, Vulkan 1.4.335, Adreno 830)") with a badge. Expected badge: **Verified** (the digest is pinned, so "Hash pending pin" must **not** appear; if it does, record it), plus the labels "Bundled" and "Selected" (the first-run default selects the bundled driver; selecting does not load it).
2. Leave **TU_DEBUG=sysmem fallback** **off** for this run.
3. Tap **Use and test** on the bundled driver. A Verified driver needs no confirmation (an Unverified one shows "Use an unverified driver?" first).
4. Read the message below the list.

**Expected healthy (this is the pass criterion)**
- Message: `Driver not loaded (<reason>); the device's own Vulkan driver stays in use`, where `<reason>` is either `driver library vulkan.ad08xx.so exports no vkGetInstanceProcAddr (a Mesa HAL module exports only HMI), so it cannot be used as a Vulkan loader` or `driver library vulkan.ad08xx.so could not be loaded: <linker message>`. Record which one you got and the linker message.
- After the refusal no row is marked **Selected**, because the failed load clears the app's selection when no known-good driver exists; the message says the device's own Vulkan driver stays in use. The screen never says "Active".
- A later launch of a title still uses the device's own driver (V8).
- **Zero** `avc: denied` lines whose `scontext`/`comm`/`name` concern `com.xenia.fold7`, `memfd` or `vulkan.ad08xx` (`logcat/avc-denied-app-related.txt` is empty). Unrelated system denials from other processes are noise; note but ignore them.
- `Driver initialised: <display name>` is **not** expected. If it appears, the package loaded as a loader on this device: record it and the exact message as a finding.

Evidence (debug build only for the `run-as` lines):

```bash
adb shell run-as com.xenia.fold7 ls -laR files/drivers                 # driver dir + vulkan.ad08xx.so (13,046,256 bytes in the pinned ZIP) + .driver-registry.json
adb shell run-as com.xenia.fold7 cat files/drivers/.driver-registry.json
adb logcat -d -v threadtime | grep -E "avc: +denied"                  # expect: no lines concerning com.xenia.fold7 / memfd / vulkan.ad08xx
adb logcat -d -v threadtime | grep -iE "linker|dlopen|vulkan\.ad08xx|libvulkan"   # loader complaints, if any
```

**Failure signals**
| Signal | Likely stage |
|---|---|
| An `avc: denied … memfd` / `execute` line for the app | SELinux blocked the memfd/exec path on this OS build. Attach the `avc` lines |
| Process dies during **Use and test** (`Fatal signal`, tombstone) | crash inside the driver or loader. **Fail**; run the collector, `adb logcat -b crash -d` |
| The message names no reason (`Driver not loaded (DRIVER_LOAD_FAILED)`) | the runtime's last error was empty; record it as a defect |
| `DRIVER_ELF_INVALID` (-10) / `DRIVER_ZIP_UNSAFE` (-9) / `DRIVER_SHA_MISMATCH` (-8) | package integrity problem (re-install a clean APK). Mismatch is blocked before native is called and shows a red "Mismatch — blocked" badge |

**Rollback:** the native layer rolls the active driver back to the last known-good one on failure (the bundled driver never loads, so none is recorded). To do it manually: **Drivers → Rollback → "Roll back to last known-good"**. To remove all driver state: `adb shell pm clear com.xenia.fold7` (re-provisions the bundled driver on next launch).

### V2b — `TU_DEBUG=sysmem` plumbing

The setting is applied when the process starts: `xe_rt_init` reads the stored toggle once and exports `TU_DEBUG=sysmem` into the process environment (merged with an existing `TU_DEBUG`). The Drivers screen says "Applied the next time the app starts."

1. **Drivers → GPU fallback → "TU_DEBUG=sysmem fallback"**: switch on. Persisted key `driver.tuDebugSysmem` (`adb shell run-as com.xenia.fold7 cat shared_prefs/<prefs>.xml` on a debug build — list `shared_prefs/` first; the prefs name is defined in `KeyValueStore.kt`).
2. **Fully restart the app** (`adb shell am force-stop com.xenia.fold7`, then launch).
3. Thermal → **Export diagnostics ZIP** and read `runtime_info.txt`: `tu_debug_sysmem=true` is the pass for *plumbing*.
4. With a title running and frames flowing, the HUD's fourth pill reads `SYSMEM TU_DEBUG=sysmem` instead of `GMEM default` (V8).

**Pass/Fail rule:** *V2b-plumbing* = Pass if step 3 shows `true`. *V2b-effect* (does the variable change what the device's own driver does) = **Blocked**: nothing in the repository shows the Adreno system driver reading `TU_DEBUG`, and the Mesa driver that reads it is not loaded. Do not record Pass.

---

## V3 — `SIGSEGV`/write-watch signal handler (`CR-B1` Bionic LP64 `sigaction` fix)

**What `CR-B1` is (`exception_bridge/src/lib.rs`):** the trampoline calls the libc `sigaction()` with a hand-declared struct. On Android LP64 that struct must be the Bionic layout `{ int sa_flags@0; sa_sigaction@8; u64 sa_mask@16; sa_restorer@24 }` = 32 bytes (`BionicLp64SigAction`, compile-time asserted), **not** the glibc layout (152 bytes, flags@136). The wrong layout would register a garbage handler/flags and turn every guest-memory write fault into a process crash. The handler also uses a per-thread 64 KiB-rounded `sigaltstack`, restores the previous handler and re-raises for faults outside the guest range, and marks write faults into `writewatch_tracker`.

**What is verifiable with this APK**

*V3a — static/host (no device):*
```bash
. /workspace/toolchains/env.sh
mkdir -p /tmp/xf7so && unzip -oq "$APK" 'lib/arm64-v8a/libxenia_android_core.so' -d /tmp/xf7so
"$ANDROID_NDK_ROOT"/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-nm -D --defined-only \
  /tmp/xf7so/lib/arm64-v8a/libxenia_android_core.so | grep -E " xe_(exc|ww)_"
# expect: xe_exc_install_thread_altstack, xe_exc_install_trampoline, xe_exc_bind_writewatch, xe_exc_uninstall_trampoline,
#         xe_ww_create, xe_ww_mark_dirty, xe_ww_drain_ranges, xe_ww_destroy
(cd emulator-core/src/main/rust && cargo test -p exception_bridge -p writewatch_tracker)   # host tests incl. the const layout asserts
```

*V3b — on device, "no crash" stability:* run the app through V1, V2, V5–V8 and a 10-minute idle/foreground-background cycle (`adb shell input keyevent KEYCODE_HOME`, reopen, rotate/fold). Then:
```bash
adb logcat -b crash -d -v threadtime | grep -E "Fatal signal|SIGSEGV|SIGBUS|com\.xenia\.fold7"
adb logcat -d -v threadtime | grep -E "Fatal signal|SIGSEGV|SIGBUS"
adb shell dumpsys dropbox --print data_app_native_crash | grep -A5 com.xenia.fold7
```
**Healthy:** no `Fatal signal 11 (SIGSEGV)` / `SIGBUS` for `com.xenia.fold7`, no `data_app_native_crash` dropbox entry for the package. A title that crashes inside the core is a finding for V8, not a handler result: the core runs on upstream's own fault handling.

*V3c — live Rust handler:* **Blocked.** Nothing installs `xe_exc_install_trampoline`. If a build ever does, expected: install returns 0 (`XE_STATUS_OK`), a deliberate write to a write-watched guest page is handled (no tombstone; `xe_ww_drain_ranges` returns that page range; stride equals the host page size), and a fault *outside* the guest range still produces a normal tombstone via the chained previous handler. **CR-B1 regression signature:** `Fatal signal 11 (SIGSEGV)` whose `fault addr` lies inside the guest arena on the first guest write after trampoline install; or `sigaction` failing at install (`STATUS_IO_ERROR` -5).

Do **not** use `kill -SEGV <pid>` as a handler test: its `si_addr` is outside the guest range, so it only proves the "unhandled → re-raise" path (and kills the app).

---

## V4 — Thermal Mode, charging guidance and tier transitions

**Code facts (`adpf_governor`, `xe_rt_*`, host):** headroom thresholds — **T1 (Warm)** enter ≥ 0.92, exit < 0.90; **T2 (Throttled)** enter ≥ 0.97, exit < 0.95; **Thermal Mode** shifts all four thresholds 0.10 earlier; every tier change after the first waits a 30 s dwell. Tier targets with Thermal Mode on: T0 = base target (60 fps, 6 worker threads), T1 = `min(base, 30)` fps / 4 threads / HUD downsample 2, T2 = `min(base, 20)` fps / 2 threads / HUD downsample 4. The HUD labels them Cool T0 / Warm T1 / Throttled T2. Headroom comes from `AThermal_getThermalHeadroom` (5 s forecast), polled every 500 ms by the host while a title runs. With Thermal Mode off every tier keeps the base target (ADR-0018). The host applies a target below 60 fps to the frame limit, as `min(profile limit, target)`. A run with these thresholds is not verified on device (ADR-0015).

**V4a — steps that need no title:**
1. **Thermal → "Thermal governor" → Thermal Mode** switch: turn on. Expect the text "On: games are held to 30 or 20 FPS when the phone gets warm, to run a little cooler." Turn off again: "Off (default): games keep their own frame rate. Android still slows the phone when it gets hot." The line "Saved. It will apply when a game session starts." is not expected once the runtime is initialised (V1: "Runtime: initialised"). Force-stop and relaunch: the switch keeps its state.
2. Plug in the charger (USB). Within a few seconds the **"Reduce charging heat"** guidance card should appear (Samsung wording mentions "Pause USB Power Delivery"); **Dismiss** hides it, **Don't show again** persists (`thermal.guidance.dontShowAgain`) and a **Show charging-heat guidance again** button replaces it.
3. Record the OS thermal baseline: `adb shell dumpsys thermalservice` (collector: `dumpsys/thermalservice.txt`). Note the current thermal status and skin/battery temperatures.

**Pass (V4a):** toggle + persistence + guidance card behave as above and nothing crashes.

**V4b — transitions with a title running (needs heat):** run a title for ≥ 15 minutes with the HUD on (V8) and the collector's `dumpsys thermalservice` before, during and after. Expected: the THERMAL pill reads `Cool T0` while headroom is below 0.92; it moves to `Warm T1` or `Throttled T2` only after headroom crosses a threshold, and never changes twice within 30 s (a single change can skip a tier when headroom crosses both thresholds); while it is above Cool, the FPS pill falls to or below the tier's target; with Thermal Mode on, tiers are entered 0.10 earlier. Export the diagnostics ZIP and use `xenia-telemetry report` → "Thermal Transitions", "Time in T0/T1/T2" (see the telemetry runbook). The 38–43 °C skin-temperature calibration of the 0.92/0.97 thresholds (FR-THM-4) is a separate, device-only calibration.

**Failure signals:** Thermal Mode toggle does not persist after force-stop/relaunch; guidance card never appears while charging (or appears with non-Samsung wording on a Samsung device); any crash while toggling; tier flapping faster than the dwell.

---

## V5 — Cover / Flat / Flex posture transitions

**Code facts (`PostureMapper`, `GameLayoutPlanner`, `ShellLayout`):**
- Posture is computed from the **maximum window metrics of the display** plus the Jetpack WindowManager folding feature.
- Hinge present: half-opened **and** horizontal fold line → **Flex (tabletop)**; any other folding feature (flat, or half-opened with vertical "book" fold) → **Flat**.
- No hinge feature: smallest side of the display < **600 dp** → **Cover**; otherwise **Flat**. (The 600 dp threshold is a heuristic marked unverified on device.)
- The game surface is the largest exact 16:9 integer viewport that fits (inner display 2184x1968 gives 2176x1224, cover 2520x1080 gives 1920x1080, tabletop top half 2184x984 gives 1744x981).
- **Flex split** (Thermal → Display → **Flex split**, default **on**): in Flex posture the window is split — content in the upper band, a synthesised 32 dp hinge safe band + 8 dp clearance, and the lower band with the navigation bar (and, on Play, a "Controls (Flex)" pane: "On-screen controls arrive with the input milestone."; there is no touch controller). With the switch off the layout stays full-screen even half-open.
- The Play screen requests sensor-landscape while it is shown; whether the system honours that on the inner display is unverified on device.
- Navigation: compact width (cover) → bottom bar; ≥ 600 dp → rail; the inner display (~856 dp) is "Expanded"/two-pane only if ≥ 840 dp (larger display size/font scale can drop it to Medium).
- The posture is pushed to native via `xe_rt_update_surface` only while the Play surface is attached. There is **no on-screen posture label** (`postureLabel()` exists but is not displayed).

**Steps** (keep the app open on **Play** for the Flex step, otherwise on any tab):
1. **Cover:** fold the phone closed, wake the cover display, open the app. Expect bottom navigation bar, single column, no rail.
2. **Flat:** unfold fully. Expect navigation rail on the side; Play full-bleed; letterboxed 16:9 game box, never stretched.
3. **Flex:** half-fold into tabletop (hinge horizontal, ~90–120°). With **Flex split** on, expect: content confined to the upper half, an empty 32 dp band at the hinge, navigation bar in the lower half (and "Controls (Flex)" when on Play). Turn **Flex split** off → full-screen again.
4. Repeat transitions Cover→Flat→Flex→Flat→Cover 3× quickly and slowly; rotate in Flat; split-screen the app on the inner screen (must **not** be mistaken for Cover: 428 dp window on a ~856 dp display). Repeat once with a title running (V8): the title keeps running, the picture stays 16:9 and the status line stays readable.
5. Evidence per posture: `adb exec-out screencap -p > V5-<posture>.png` (inner display) and the collector's `dumpsys/device_state.txt` (current device state/fold state as the platform reports it; best effort — Samsung may restrict it). Optional: `adb shell wm size` / `adb shell dumpsys window displays | grep -iE "mBaseDisplayInfo|fold"`.

**Expected healthy:** layout changes immediately without restart (the activity declares `configChanges` for orientation/screenSize/layout/density/uiMode), no relayout loop, no crash, game box stays 16:9 letterboxed, nothing focusable inside the hinge band.

**Failure signals:** Cover display treated as Flat (rail on a narrow cover) or Flat treated as Cover; Flex not triggering at tabletop or triggering on a book-style (vertical hinge) fold; controls overlapping the hinge; activity recreated (state lost) on fold; crash/ANR (`logcat/filtered-crash-linker.txt`).

---

## V6 — Gamepad input routing

**Code facts (`GamepadEventRouter`, `MainActivity`, `ControllerScreen`):** the activity's `Window.Callback.dispatchKeyEvent` hands key events to `GamepadEventRouter`; it forwards (and **consumes**, returns true) only when **enabled** (= the Play surface is attached), the event `source` is GAMEPAD/JOYSTICK, and the key is not reserved (`BACK`, `HOME` and similar system keys are never bound). ACTION_DOWN with `repeatCount==0` → `xe_input_push_key(0, keyCode, true)`; ACTION_UP → false; joystick motion events push the 10 axes (X, Y, Z, RZ, LTRIGGER, RTRIGGER, BRAKE, GAS, HAT_X, HAT_Y) via `xe_input_push_motion` to player 0. The emulator host's input driver reads the connected mask and the pad state from the runtime. The default native stick deadzone is 0.06: a title applies the XInput deadzone itself and the two stack as `native + game * (1 - native)`. `BUTTON_L2` / `BUTTON_R2` (key codes 104 / 105) count as full triggers. The Controller screen only lists devices, remaps and deadzones; there is **no on-screen "button pressed" indicator**. There is no rumble.

**Steps**
1. Pair a Bluetooth gamepad (or plug a USB-C pad). **Controller** screen → "Connected controllers" must list it (empty state: "None detected. Connect a gamepad over USB-C or Bluetooth.").
2. `adb shell dumpsys input | grep -iE -B2 -A8 "gamepad|joystick"` (collector: `dumpsys/input-head.txt`) — device present with sources including `gamepad`/`joystick`. Raw events on the host: `adb shell getevent -il` then press buttons (Ctrl-C to stop).
3. **Remap:** on Controller tap **Remap** for a button, "Press a button for <X>" → press a pad button → mapping applied; pressing the same physical button for a second target shows the conflict dialog ("Swap with <existing>" / "Cancel"); BACK/HOME are never accepted as bindings. **Reset** per button and **Reset everything to default** restore defaults. Adjust a deadzone slider and relaunch: it persists.
4. **Routing:** go to **Play**. With the pad, press A/B/X/Y and the D-pad; the Compose UI must **not** react (no focus movement/selection) because the router consumed the events. Go back to **Library**: the same buttons now navigate the UI (router disabled). Move both sticks on Play: no crash/ANR.
5. **Disconnect:** switch the pad off while on Play. Toggle **"Pause when a controller disconnects"** (description: "Otherwise inputs neutralize and a toast appears.") and repeat; verify the toast/pausing behaviour matches the setting.
6. **In a title (V8):** the pad moves the title's own menus. When the title or the system shows a dialog over the game (message box, storage device selector, sign-in), answer it with the pad; touch does nothing there.

**Expected healthy:** pad listed with its name; remap/conflict/reset work and persist; Play consumes pad input; Library does not; the title reacts to the pad; no crash.
**Failure signals:** pad not listed though `dumpsys input` shows it; pad input navigates the Compose UI while Play is attached; pad input ignored in a running title; remap accepts BACK/HOME; crash on disconnect (`logcat/filtered-crash-linker.txt`).

---

## V7 — Where game files go and what the Library offers

**Do not put copyrighted content you do not own in this test.** For a procedure check without a game, generate the synthetic fixtures (none contains code or data from a real title):
```bash
python3 scripts/smoke/make_synthetic_guest.py ./synthetic     # synthetic-guest.xex, synthetic-disc.iso, synthetic-titled.xex, synthetic-titled-disc.iso, synthetic-invalid.xex
```

**Two sources (`TitleScanner`, `LibraryViewModel`):**

| Source | Offered kinds | How the core gets the file |
|---|---|---|
| The app's own games folder, `/sdcard/Android/data/com.xenia.fold7/files/games/` (`getExternalFilesDir("games")`) | `.iso`, `.xex`, and extensionless Games on Demand / Arcade packages recognised by their first four bytes (`LIVE`, `PIRS`, `CON `); sub-folders are scanned to depth 6, at most 5,000 entries | a real path |
| A folder picked with **Add folder** (Storage Access Framework tree grant, read-only, persisted) | `.iso` only | the app opens the document read-only, detaches the descriptor and registers it with the runtime; at launch the runtime duplicates it and the core opens `/proc/self/fd/<fd>` (Android refuses to open a provider's document a second time by path, so the core duplicates the descriptor instead; the duplicate stays open until the next launch or shutdown) |

A loose `.xex` or a package needs its sibling files, which a descriptor cannot provide, so those are not offered from picked folders: the Folders card says "A loose .xex needs its whole folder, which a picked folder cannot provide. Use a disc image (.iso), or put the game folder in the app's games folder." Put such a game's whole folder in the games folder instead.

**Steps**
1. Put files in the games folder (start the app once so it exists, or create it):
   ```bash
   adb shell mkdir -p /sdcard/Android/data/com.xenia.fold7/files/games
   adb push ./synthetic/synthetic-disc.iso /sdcard/Android/data/com.xenia.fold7/files/games/
   ```
   Android 11+ hides `Android/data` from file managers; `adb` can write there. Tap **Rescan**: the title card reads `<file name>` with `ISO · <size> MiB` (or `GiB`).
2. **Library → Add folder** → pick a folder that holds an `.iso` (for example `adb push` one to `/sdcard/XF7Test/`) → confirm the grant. The empty state "No folders yet. Pick the folder that holds your own game files; access is read-only and remembered." disappears; the folder is listed under **Folders** with a **Remove** button. A `.xex` in that folder is not listed.
3. For a title from a picked folder, **Open file (no copy)** → message "<name> ready (<N> bytes, no copy)" (for an unreadable file "Unreadable: …"). For a title in the games folder the message is "<name> is in the app's games folder, nothing to open".
4. **Launch** → see V8.
5. **Persistence:** reboot the phone (`adb reboot`), reopen the app: the picked folder is still listed and rescans without re-prompting (persisted grant). Then **Remove** the folder; it disappears and the grant is released.
6. Confirm no broad storage access: `adb shell dumpsys package com.xenia.fold7 | grep -E "permission"` shows no `READ/WRITE_EXTERNAL_STORAGE`, `MANAGE_EXTERNAL_STORAGE`, `INTERNET`.

**Per-title presets.** At launch the app writes each bundled preset to `<filesDir>/xenia/config/<TITLEID>.config.toml` unless that file already exists, so your edits survive, and passes the base profile to the host, which writes it to `<filesDir>/xenia/xenia-edge.config.toml`. Upstream loads the preset that matches the title's ID. The presets are settings, not test results.

**Expected healthy:** as above. **Failure signals:** picker does not open or returns without a listing; "Unreadable: … has no known size" for a normal file (provider returned no size); grant lost after reboot; folder not removable; a file of a kind that §7's table says is offered is missing from the list; any crash during scan of a large tree (hang/ANR).

---

## V8 — Launch a title and judge framerate

This is the only scenario whose result says anything about performance. The numbers come from your own recorded run. Frame rates seen on one Galaxy Z Fold 7 with title ID 4156084E were 30 FPS while the phone was cool and 24 and 20 FPS when the thermal governor capped it. That is one title in one scene, not a benchmark.

**Setup**
1. Install the **release** build (§4). The debug build runs the Rust runtime and host glue unoptimized and is not comparable.
2. Have the title in the games folder or an `.iso` in a picked folder (V7). Let the device cool to its idle temperature; unplug the charger; close other apps. Note the display refresh-rate setting (Settings → Display). Start with Thermal Mode in a known state (V4a) and record it.
3. **Thermal → Display → Telemetry HUD** ("Off by default. Shows FPS, frame times, thermal state and driver status."): switch on.

**Steps**
1. **Library →** the title → **Launch**. On success the message is "Launched <name>" and the app opens **Play**. Failure texts: "This build does not contain the emulator core, so <name> cannot start" (core not linked), "Could not launch <name> (<STATUS>): <reason>", for example a reason of the form `Launching the title failed: the file is not a disc image, package or executable the emulator can launch (status C00000BB)` or `... the title's executable is missing or could not be loaded (status C0000225)`. "A title is already running. Stop it on the Play tab first." appears if a title still holds the host.
2. The status line at the top right of Play reads `Booting`, then `Running` (or `Failed: <reason>`). A failed launch leaves the process usable for the next launch.
3. Read the HUD (top left of the game viewport). **Row 1 is the data-source badge.** It reads **ON-DEVICE** for frames that came from the native telemetry ring on a physical device and **SIMULATED DATA** otherwise (the app decides "physical" from the build fingerprint, hardware and product strings; it is not an independent measurement). If it reads SIMULATED DATA on the Fold 7, stop: record it as a defect and do not use the numbers. With no presented frame the HUD says `No frames in the native telemetry ring yet`.
4. Below the badge are the pills: `FPS` (the guest's window-average presentation rate, one decimal), `1% LOW` (`n/a`: the native snapshot carries no percentiles), `THERMAL` (`Cool T0`, `Warm T1` or `Throttled T2`) and `GMEM default` (`SYSMEM TU_DEBUG=sysmem` when the toggle is on). The detail rows show `ADPF target / actual`, the driver name and status, the page size and `n/a` for values the snapshot does not carry.
5. Let the title run through its shader warm-up (the first minutes are not representative) and then for the period you want to judge. The host reports about twice a second, so the FPS pill moves slowly.
6. **Record**, with the time of each reading: APK SHA-256 and variant; device model and Android build; the title's ID and the preset used (`<filesDir>/xenia/config/<TITLEID>.config.toml`, and any edits); Thermal Mode; charger state; start and end temperature (`adb shell dumpsys thermalservice`); the FPS and THERMAL pill readings at a fixed interval (for example every 30 s); the badge text; anything visually wrong. Then export the diagnostics ZIP (Thermal → **Export diagnostics ZIP**) and pull it (telemetry runbook): it holds one record per 500 ms window, not per frame, so it cannot show single-frame hitches.
7. **Pause and resume:** press Home, or open another tab, then return. Leaving Play or stopping the activity pauses the title (audio mutes, guest threads park at a safepoint) and the status line reads `Paused`; returning resumes it, and the title sees the elapsed time. A guest thread that never reaches a safepoint keeps the state at `Running`.
8. **Stop:** tap **Stop**. After a title has started, the process cannot take another title: the app restarts itself and opens on Library. A title that ends by itself leaves the status line with its reason (`The title exited`, `The title ended` or `The next title could not be launched`) followed by "Tap Stop to restart the app."

**No game needed for a procedure check:** `synthetic-guest.xex` (games folder) runs a tiny guest that never presents a frame, so expect `Running` with the HUD message above; `synthetic-invalid.xex` is refused with a readable reason; `synthetic-disc.iso` from a picked folder exercises the descriptor path.

**Expected healthy:** Booting → Running; the badge says ON-DEVICE; the FPS pill updates; the THERMAL pill follows V4b; pause/resume and Stop behave as above; no `Fatal signal`. Any framerate judgment (for example whether a title holds its target) is yours to make from the recorded readings.

**Failure signals:** `Failed: …` with a reason; badge SIMULATED DATA on the device; HUD never leaves "No frames in the native telemetry ring yet" for a title that shows a picture; a picture without audio, or audio that stutters when the FPS pill is steady; a crash or tombstone; Stop leaving the app unresponsive.

---

## V9 — Combined stability soak (optional but recommended)

Run Library → Drivers (Use and test) → Thermal (export ZIP) → Controller → Play (with a title) for 15 minutes with fold/unfold cycles, then run the collector. Healthy: `SUMMARY.txt` shows `fatal_signal_lines=0`, `avc_denied_app_related=0`, process still alive (`pid=` present), `dumpsys meminfo com.xenia.fold7` without runaway growth (record Native Heap and TOTAL PSS at start and end).

---

## 7. Evidence collector quick reference

```bash
scripts/ops/adb-collect-diagnostics.sh --help
scripts/ops/adb-collect-diagnostics.sh --clear-logcat                 # before a scenario
scripts/ops/adb-collect-diagnostics.sh -o ./xf7-evidence/V2 --tar      # after a scenario
ANDROID_SERIAL=<serial> scripts/ops/adb-collect-diagnostics.sh         # when several devices are attached
```

Output `xf7-diag-<serial>-<UTC>/`: `SUMMARY.txt` (device facts, `avc_denied_total`, `avc_denied_app_related`, `fatal_signal_lines`, ZIPs pulled), `device/`, `logcat/` (`logcat-all.txt`, `filtered-xenia.txt`, `filtered-gpu-vulkan.txt`, `filtered-avc.txt`, `avc-denied-app-related.txt`, `filtered-crash-linker.txt`, `logcat-crash.txt`), `dumpsys/` (`thermalservice`, `meminfo`, `gfxinfo`, `package`, `device_state`, `input-head`, dropbox crash dumps), `app/` (`pid.txt`, `proc-maps-turnip.txt`, `driver-files.txt`, `driver-registry.json` — **debuggable builds only**), `diagnostics/` (pulled `xenia-diagnostics-*.zip`). Exit codes: 0 ok, 1 usage, 2 adb/device problem, 3 cannot create bundle.

## 8. Reference: status codes and known limits

**XeStatus codes you can see in the UI (`xenia_android_ffi.h`):** 1 RESTART_REQUIRED (not an error), 0 OK, -1 INVALID_ARG, -2 NOT_INITIALIZED, -3 ALREADY_INITIALIZED, -4 OUT_OF_MEMORY, -5 IO_ERROR, -6 PERMISSION_DENIED, -7 JIT_WX_MAPPING_DENIED, -8 DRIVER_SHA_MISMATCH, -9 DRIVER_ZIP_UNSAFE, -10 DRIVER_ELF_INVALID, -11 DRIVER_LOAD_FAILED, -12 CACHE_CORRUPT, -13 CACHE_STORAGE_LOW, -14 RING_FULL, -15 RING_EMPTY, -16 AUDIO_STREAM_DISCONNECTED, -17 UNSUPPORTED_PLATFORM_API, -18 CORE_NOT_LINKED, -99 INTERNAL_ERROR.

**Core status word** (`xe_rt_core_status`): `(core linked ? 0x100 : 0) | state`, with state IDLE 0, BOOTING 1, RUNNING 2, PAUSED 3, STOPPING 4, FAILED 5. The Play screen polls it every 250 ms while the activity is visible.

**Known limits that affect sign-off:**

| ID | Limit | Effect on sign-off |
|---|---|---|
| F-1 | The bundled Turnip package cannot be used without a hooked loader, which the build does not include. | V2 expects the refusal; no driver other than the device's own can be judged |
| F-2 | Exported `telemetry.json` session block is the default for fields the runtime does not set: `device_model "host-ci-synthetic-runner"`, `verification_status "host_simulated"`, `driver_status "Verified"`, `driver_sha256 000…0`, `audio_mode AAudioExclusiveLowLatency`; only `host_page_size_bytes`, `driver_name` (= active driver id) and `tu_debug_sysmem` are set by `xe_rt_init`. | Exports from the phone must not be trusted for provenance; see telemetry runbook §3.3 |
| F-3 | `xe_rt_on_frame_presented` reports `audio_underruns_delta`, `io_read_stalls_delta` and `pipeline_cache_hit_permille` as 0, and the CPU/GPU split is not measured (the average frame time stands in for CPU work). The pipeline cache store (`xe_pcs_*`) is not connected to the core. | Audio, I/O and pipeline-cache metrics are inert |
| F-4 | No logcat tags in app code; where the core logs is not verified. | failures must be inferred from system tags |
| F-5 | The page-size warning list accepts 4096, 16384 and 65536. | read the value, do not rely on the absence of a warning |
| F-6 | PGO covers the Rust runtime only. `./gradlew :app:assemblePgo -PxeniaPgo=generate` builds a separate `com.xenia.fold7.pgo` APK (`app/build/outputs/apk/pgo/app-pgo.apk`), and the C++ core is not instrumented. | Do not judge framerate on the instrumented APK. See ADR-0006, "Rust PGO runbook", and telemetry runbook section 7. |
| F-7 | No touch controls; a gamepad is required, also to answer guest dialogs. No rumble; no Xbox media player (XMP) audio. | V6 and V8 need a gamepad |
| F-8 | A guest thread that never reaches a safepoint keeps a pause request pending (state stays RUNNING). | V8 step 7 |

## 9. Sign-off sheet (copy it, fill it in on the day, keep it with the evidence bundles)

Device serial: ____________  Model (`ro.product.model`): ____________  Android (`release` / `sdk`): ______ / ______  `getconf PAGESIZE`: ______
APK SHA-256: ________________________________________________  Variant (debug / release): ________  Tester: ____________  Date (America/New_York): ____________

| ID | Item | Can reach Pass? | Evidence to attach | Result (Pass / Fail / Blocked) | Notes |
|---|---|---|---|---|---|
| P1–P4 | Device facts (adb, SDK ≥ 35, arm64, PAGESIZE recorded) | Yes | terminal log | | |
| P5–P7 | Host audit (16 KiB ELF, zipalign, SHA-256, permissions, no AudioTrack) | Yes | audit output | | |
| I1–I3 | Install, first launch, permissions | Yes | install output, screenshot | | |
| V1 | Page size: card shows `Host page size` equal to P4, no warnings, ZIP `host_page_size_bytes` equal to P4 | Yes | card screenshot, `runtime_info.txt` | | |
| V2 | Bundled Turnip refused with a reason, device driver stays in use, zero app-related avc denials | Yes | UI screenshot (message text), `avc-denied-app-related.txt` | | |
| V2b-plumbing | `tu_debug_sysmem=true` in `runtime_info.txt` after toggle + restart | Yes | ZIP | | |
| V2b-effect | `TU_DEBUG=sysmem` changes driver behaviour | **No — Blocked (F-1)** | — | Blocked | |
| V3a | `CR-B1` static: symbols exported, `cargo test -p exception_bridge` | Yes (host) | command output | | |
| V3b | No SIGSEGV/SIGBUS tombstones over the soak | Yes | `fatal_signal_lines=0`, dropbox empty | | |
| V3c | Live Rust handler / write-watch dirty-page routing | **No — Blocked** (nothing installs it) | — | Blocked | |
| V4a | Thermal Mode toggle persists; charging-heat guidance | Yes | screenshots | | |
| V4b | Tier transitions T0→T1→T2→T0 with hysteresis/dwell, with a title running | Yes (needs heat) | HUD screenshots, `thermalservice`, diagnostics ZIP | | |
| V5-Cover | Cover posture layout | Yes | screenshot | | |
| V5-Flat | Flat posture layout | Yes | screenshot | | |
| V5-Flex | Flex tabletop split + hinge band; Flex split switch | Yes | screenshot | | |
| V5-Trans | Repeated transitions, no recreate/crash, also with a title running | Yes | collector bundle | | |
| V6 | Gamepad listed, remapped, consumed on Play, drives a title and its dialogs | Yes | `dumpsys/input-head.txt`, screenshots | | |
| V7 | Games folder and picked-folder listing per the table, open (no copy), persistence after reboot, removal | Yes | screenshots, `dumpsys package` | | |
| V8 | Launch, badge `ON-DEVICE`, HUD readings recorded, pause/resume, Stop restarts the app | Yes | HUD screenshots, readings log, diagnostics ZIP | | |
| V9 | 15-minute soak, no crash, no app-related avc, stable PSS | Yes | collector bundle | | |

Overall verdict: ☐ Proceed ☐ Proceed with Blocked items accepted ☐ Do not proceed — reason: ______________________________

## 10. Abort / rollback

| Situation | Action |
|---|---|
| A driver action fails or crashes the app | Drivers → **Roll back to last known-good**; if the app cannot start: `adb shell pm clear com.xenia.fold7` |
| Any scenario leaves the app in a bad state | `adb shell am force-stop com.xenia.fold7`, relaunch; else `adb shell pm clear com.xenia.fold7` (wipes drivers, prefs, presets, SAF grants held by the app) |
| Abandon the sideload entirely | `adb uninstall com.xenia.fold7` (removes app data, extracted drivers, the games folder and exported ZIPs under `Android/data/com.xenia.fold7/`; pull what you need first) |
| You changed Auto Blocker / Play Protect | restore the setting and note it on the sheet |
| Synthetic test files | `adb shell rm -r /sdcard/XF7Test` |

Nothing in this procedure modifies system partitions, requires root, or writes outside the app sandbox and `/sdcard/XF7Test`.
