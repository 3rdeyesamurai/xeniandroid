# Galaxy Z Fold 7 — On-Device Sideload & Verification Runbook

- **Audience:** the device owner (user) with a physical Samsung Galaxy Z Fold 7 and a USB-C cable.
- **Repo state this runbook was grounded in:** `main` @ `67fa0df041d9a5ddc3ef844ec68515f7aa7473e7` (APK `versionName 0.1.0-m0`, `versionCode 1`).
- **Companion docs:** [telemetry-observability-runbook.md](telemetry-observability-runbook.md) (what to do with the evidence) and `scripts/ops/adb-collect-diagnostics.sh` (evidence collector).
- **Honesty rule (AGENTS.md §7):** every item below is **unverified on device (pending user sideload)** until you record a *Pass* in the sign-off table (§9) with attached evidence. Nothing in this document, in the repo's host/CI gates, or in the "expected" columns is a measurement from a Fold 7. "Expected" means *what the code says a healthy run looks like*; the device decides.

---

## 1. Build identity (verified from the code)

| Fact | Value | Source |
|---|---|---|
| applicationId / namespace | `com.xenia.fold7` | `app/build.gradle.kts` |
| Launcher activity | `com.xenia.fold7.MainActivity` (exported, MAIN/LAUNCHER) | `app/src/main/AndroidManifest.xml` |
| Application class | `com.xenia.fold7.XeniaApplication` | manifest |
| minSdk / targetSdk / compileSdk | 35 / 36 / 36 (Android 15 minimum; Android 16 target) | `aapt2 dump badging` on the built APK |
| ABI | `arm64-v8a` only | `abiFilters`, APK `lib/arm64-v8a/` |
| Native libs in the APK | `libxenia_android_core.so`, `libc++_shared.so`, `libandroidx.graphics.path.so` | `unzip -l` |
| Native packaging | `useLegacyPackaging = true` (`extractNativeLibs=true`, .so entries DEFLATED; the ELF `PT_LOAD` alignment of `0x4000` is the binding 16 KiB check) | `app/build.gradle.kts`, ADR-0007 |
| Debug APK path | `app/build/outputs/apk/debug/app-debug.apk` (debug-signed, `debuggable=true`) | Gradle default; present in the RC worktree |
| Release APK path | `app/build/outputs/apk/release/app-release-unsigned.apk` — **unsigned (`signingConfig = null`), not installable** until signed with the user's keystore (reserved for Gate 4) | `app/build.gradle.kts` |
| Permissions | no `INTERNET`, no `MANAGE_EXTERNAL_STORAGE` (CI gate NFR-14); storage is SAF only | manifest, `check-no-internet-perm.sh` |
| Backup | `allowBackup=false`, cloud-backup and device-transfer excluded | `data_extraction_rules.xml` |
| Bundled driver | `assets/drivers/turnip-a8xx-pinned.zip` (SHA-256 `27e400a39cae06ac22695d74b837449868f712c679662c5793776bd575eca3bd`) containing `vulkan.ad08xx.so` + `meta.json`; manifest id `turnip-a8xx-v26.0.0-rc08` (Mesa Turnip A8xx, Vulkan 1.4.335) | `assets/drivers/driver-manifest.json` |
| App screens (bottom bar / rail order) | Library, Drivers, Thermal, Controller, Play | `ui/AppDestination.kt` |

The **debug** APK is what you sideload for this runbook: it is the only installable artifact, and its `debuggable=true` flag lets the collector use `run-as` to read the extracted driver files and `/proc/<pid>/maps`. A future signed release build is **not** debuggable; the `run-as`-based checks will then report "not available" (that is expected, not a failure).

## 2. What this build can and cannot show (read before you start)

These limits come from reading the code at the commit above; they decide which sign-off items can reach **Pass** with this APK. Items that cannot are marked **Blocked** in §9 — record them as *Blocked*, never as *Pass*.

| Area | What the code does today | Consequence on the device |
|---|---|---|
| Game launch | `xe_rt_launch_title` only stores the SAF URI (`active_title_uri`); no Xenia core is called. The "Play" tab hosts a SurfaceView (black) and the HUD overlay. | No game renders. FPS, frame-time and GPU counters **do not exist yet**. |
| Frame telemetry | `xe_rt_on_frame_presented` (the only producer of telemetry-ring records and the only input to the ADPF governor step) has **no Kotlin/JNI caller** in this repo; it is meant to be called by the patched Xenia core. | HUD stays "Waiting for telemetry…"; Native-runtime card shows "ADPF: no frames yet (start a title)"; exported `telemetry.json` has `records: []`. **Thermal tier transitions cannot be exercised end-to-end** with this APK. |
| Signal handler | `xe_exc_install_trampoline` / `xe_exc_bind_writewatch` are exported by `libxenia_android_core.so` but nothing in the app calls them (upstream `exception_handler_posix.cc` would). | The `CR-B1` fix is verifiable **statically** (struct layout asserts, exported symbols) and as "no crash on device"; **live handler behaviour cannot be exercised** until the core is linked. |
| Vulkan driver | `xe_turnip_open_vulkan` does `memfd_create` → seal → `android_dlopen_ext` (sphal namespace, then memfd-only retry) → `dlsym("vkGetInstanceProcAddr")`. It never creates a VkInstance/VkDevice. | "Driver initialised" proves the ICD **loads and exports its entry point** on this device's linker/SELinux. It does not prove Adreno 830 rendering. |
| `TU_DEBUG=sysmem` | The toggle is persisted and recorded (atomic flag, `runtime_info.txt`, telemetry session) but **nothing calls `setenv("TU_DEBUG")`** and the flag has no reader besides tests. ADR-0004/contract say the loader "sets/clears TU_DEBUG"; the code only *records* it. | The toggle's **plumbing** is checkable; its **effect on the driver is not observable and is expected to be nil** (finding **F-1**, §8). |
| Logging | The native code links `liblog` but never calls it; the app uses no `Log.*`. There are **no app-defined logcat tags**. | Success is read from UI state and files; failure evidence comes from *system* tags (`linker`, `libc`, `DEBUG`, `AndroidRuntime`, `auditd`/`avc`). Silence in logcat is not proof of success. |
| AAudio | Not exposed by the JNI facade in this build ("AAudio: not exposed by the native JNI facade in this build"). | Audio items are out of scope for this runbook. |

## 3. Prerequisites

### 3.1 Host

Source the repo toolchain (adds `adb` from the SDK `platform-tools`, `aapt2`, `zipalign`, NDK LLVM tools):

```bash
. /workspace/toolchains/env.sh          # on the build box; on your own machine install Android platform-tools instead
adb version                              # any recent platform-tools; the collector only needs `adb`
```

You also need the APK on the machine that has the USB cable. If you build on the box, copy `app-debug.apk` to that machine (or run `adb` there with the file).

### 3.2 Device (Galaxy Z Fold 7)

1. **Developer options:** Settings → About phone → Software information → tap *Build number* 7×. Then Settings → Developer options → enable **USB debugging**.
2. Connect the USB-C cable; on the phone accept **Allow USB debugging?** (tick *Always allow from this computer* if it is your own machine).
3. Samsung gotcha (not repo-verified): if `adb devices` shows `unauthorized`/`offline`, or the install is refused, check **Settings → Security and privacy → Auto Blocker** (it can block USB commands and unknown-source installs) and **Play Protect** prompts. Turn Auto Blocker off for the session and note it in the sign-off sheet.
4. Charge ≥ 50 %, unlock the screen for the first launch, keep the device cool (this is the baseline for thermal observations).

### 3.3 Preflight device facts (P1–P4)

Run these and record the output; they are the baseline for everything else.

```bash
adb devices                                          # expect: <serial>  device     (not unauthorized/offline)
adb shell getprop ro.product.manufacturer            # expect: samsung
adb shell getprop ro.product.model                   # record (recorded, not asserted by the repo)
adb shell getprop ro.product.device                  # record
adb shell getprop ro.hardware                        # record (Qualcomm platform string)
adb shell getprop ro.board.platform                  # record
adb shell getprop ro.build.version.release           # expect: 15 or 16
adb shell getprop ro.build.version.sdk               # expect: >= 35 (minSdk is 35; 35 = Android 15, 36 = Android 16)
adb shell getprop ro.product.cpu.abilist             # expect: contains arm64-v8a
adb shell getconf PAGESIZE                           # expect: 16384   (16 KiB kernel page size)
adb shell getprop ro.hardware.vulkan                 # record (Adreno system Vulkan driver name)
```

| ID | Check | Healthy | Failure / stop signal |
|---|---|---|---|
| P1 | `adb devices` | one line ending `device` | `unauthorized` → unlock + accept prompt; `offline` → replug / `adb kill-server`; empty → cable/USB mode/driver |
| P2 | `ro.build.version.sdk` | ≥ 35 | < 35 → install fails with `INSTALL_FAILED_OLDER_SDK`; stop |
| P3 | `ro.product.cpu.abilist` | includes `arm64-v8a` | missing → `INSTALL_FAILED_NO_MATCHING_ABIS`; stop |
| P4 | `getconf PAGESIZE` | `16384` | `4096` → this device/kernel is **not** running 16 KiB pages; the 16 KiB items (V1) cannot be claimed. Record and continue only for the other items |

The target facts (Snapdragon 8 Elite, Adreno 830, Android 15/16 16 KiB kernel) are *project assumptions* (AGENTS.md §1); P1–P4 are how you find out whether this particular unit matches.

## 4. Prepare and audit the APK (host, before touching the phone)

On the build box (these are the same checks CI runs; they do **not** touch the device):

```bash
cd /workspace/projects/xenia-fold7-apk/repo      # or your worktree
. /workspace/toolchains/env.sh
./gradlew --no-daemon --console=plain assembleDebug      # GATE-C1; output: app/build/outputs/apk/debug/app-debug.apk
APK=app/build/outputs/apk/debug/app-debug.apk

python3 scripts/ci/apk_audit.py --legacy-packaging "$APK"    # C4 16 KiB ELF, C5 zero SVE, C6 no libvulkan, APK packaging
"$ANDROID_ZIPALIGN" -c -P 16 -v 4 "$APK" | tail -1           # expect: Verification successful
"$ANDROID_HOME/build-tools/37.0.0/aapt2" dump badging "$APK" | grep -E "^package|minSdkVersion|targetSdkVersion|native-code"
sha256sum "$APK"                                             # record: ties the sign-off sheet to one exact APK
```

Healthy output (what the tools printed for the RC debug APK on the box; no device involved): every `libxenia_android_core.so` `PT_LOAD` line reads `align=0x4000,0x4000,0x4000,0x4000`, `NEEDED` contains no `libvulkan.so`, "0 SVE/SVE2/SME", `0 violation(s)`, and `zipalign` reports `Verification successful`. `aapt2` shows `package: name='com.xenia.fold7'`, `minSdkVersion:'35'`, `targetSdkVersion:'36'`, `native-code: 'arm64-v8a'`.

| ID | Check | Healthy | Failure |
|---|---|---|---|
| P5 | `apk_audit.py --legacy-packaging` | `0 violation(s)` | any `FAIL [C4]` (alignment < 0x4000) → do **not** sideload; the app would not be 16 KiB-safe |
| P6 | `zipalign -c -P 16 -v 4` | `Verification successful` | anything else → rebuild |
| P7 | APK SHA-256 recorded | hash written in the sign-off sheet | — |

## 5. Install and first launch

```bash
adb install -r -d "$APK"              # -r reinstall keeping data, -d allow downgrade; prints: Success
adb shell pm list packages com.xenia.fold7     # expect: package:com.xenia.fold7
adb shell dumpsys package com.xenia.fold7 | grep -E "versionName|versionCode|flags=|requested permissions" -A3 | head -20
adb logcat -b all -c                  # (or: scripts/ops/adb-collect-diagnostics.sh --clear-logcat) start from a clean log
adb shell am start -n com.xenia.fold7/.MainActivity     # Status: ok
adb shell pidof com.xenia.fold7       # expect: a pid (process is alive)
```

| ID | Check | Healthy | Failure / rollback signal |
|---|---|---|---|
| I1 | `adb install` | `Success` | `INSTALL_FAILED_*` (see P2/P3); on Samsung also Auto Blocker/Play Protect. Nothing was installed, nothing to roll back |
| I2 | App opens to **Library** with a dark theme; bottom bar (Cover, compact) or rail (inner screen) shows Library, Drivers, Thermal, Controller, Play | UI renders, no crash dialog | "Xenia Fold 7 keeps stopping" / `AndroidRuntime` `FATAL EXCEPTION` / `Fatal signal` in `adb logcat -b crash -d` → capture with the collector, then roll back (§10) |
| I3 | Requested permissions | no `INTERNET`, no `MANAGE_EXTERNAL_STORAGE` (only the androidx `…DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION`) | any of the two banned permissions → stop and report |

Take a baseline evidence bundle now (`scripts/ops/adb-collect-diagnostics.sh -o ./xf7-evidence`) before running scenarios; keep it as "baseline". The collector needs only `adb` and bash; see §7.

## 6. Scenarios and evidence workflow

For **each** scenario V1–V8: (1) `scripts/ops/adb-collect-diagnostics.sh --clear-logcat`, (2) perform the scenario on the device, (3) run `scripts/ops/adb-collect-diagnostics.sh -o ./xf7-evidence/<scenario-id> --tar`, (4) read `SUMMARY.txt` then the files named below, (5) record Pass/Fail/Blocked in §9. Screenshots: `adb exec-out screencap -p > V1-card.png`.

Useful global filters (the collector writes these for you under `logcat/`):

```bash
adb logcat -d -v threadtime | grep -E "avc: +denied"                                  # SELinux denials (any app)
adb logcat -d -v threadtime | grep -E "avc: +denied" | grep -E "com\.xenia\.fold7|memfd|vulkan\.ad08xx|untrusted_app"   # app-related
adb logcat -b crash -d -v threadtime                                                   # crash buffer
adb logcat -d -v threadtime | grep -iE "xenia|adreno|vulkan|avc"                       # the four keywords from the brief
```

---

## V1 — 16 KiB page-size runtime (Thermal screen "Native runtime" card)

**Why it is "unverified on device":** host CI proves ELF alignment and the Rust `host_page_size()` logic; only the device proves the kernel page size and that the shipped `.so` files load on it.

**Steps**
1. Confirm P4 (`getconf PAGESIZE` = 16384).
2. In the app open **Thermal** (third destination). Scroll to the **Native runtime** card (the last card).
3. Wait for "Checking native runtime…" to resolve, then read the card.
4. Tap **Export diagnostics ZIP** and read the status line under the button (details in the telemetry runbook).

**Expected healthy (strings are exact from `PerformanceScreen.kt` / `NativeRuntimeProbe.kt` / `NativeDiagnosticsViewModel.kt`):**
- `Linked: Kotlin → JNI → Rust`
- banner line (monospace): `hello_from_rust: xenia-android-runtime (M1)`
- `Host page size: 16384 B (16 KiB)` ← **this exact value is the pass criterion**
- `Telemetry ring header: 192 B` and `Telemetry slot: 64 B`
- **no** red `Warning: …` lines
- `Runtime: initialised`
- `ADPF: no frames yet (start a title)` (expected in this build, see §2) and `AAudio: not exposed by the native JNI facade in this build`
- after Export: `Diagnostics saved to /storage/emulated/0/Android/data/com.xenia.fold7/files/diagnostics/xenia-diagnostics-<epoch-ms>.zip`

**Caution:** the probe's warning list accepts 4096, 16384 *and* 65536 as "allowed" page sizes, so a **4096 B** reading shows **no warning**. Pass requires reading `16384 B (16 KiB)` yourself, matching P4.

**Failure / rollback signals**
| Signal | Meaning |
|---|---|
| `Native runtime not linked` + reason `UnsatisfiedLinkError…` | `libxenia_android_core.so` did not load. Check `logcat/filtered-crash-linker.txt` for `linker`/`dlopen failed` (alignment / ABI). **Fail** |
| `Host page size: 4096 B` | kernel is 4 KiB: 16 KiB claims do not hold for this unit. Record **Fail (page size ≠ 16 KiB)** |
| `Warning: telemetry slot is … B, contract says 64 B` or `ring header … expected 192 B` | native/contract mismatch. **Fail** |
| `Runtime: init failed (<STATUS>)` | `xe_rt_init` returned an error status (see §8 status table). **Fail** |
| Android shows an "app isn't 16 KB compatible" style dialog or the process dies at launch | packaging/alignment problem. Capture bundle, **uninstall** (§10) |

**Evidence:** screenshot of the card, `SUMMARY.txt` (`getconf_PAGESIZE`), `diagnostics/xenia-diagnostics-*.zip` → `runtime_info.txt` must contain `host_page_size_bytes=16384`.

---

## V2 — Bundled Turnip A8xx v26.0.0-rc08 (`vulkan.ad08xx.so`) via `memfd_create` + sphal `android_dlopen_ext`

**What the code does (`turnip_loader::dlopen_turnip_library_with_dir`, Android path):**
1. Reads the extracted `vulkan.ad08xx.so`, validates ELF64/AArch64.
2. `memfd_create("xenia_turnip_icd", MFD_CLOEXEC|MFD_ALLOW_SEALING)` (raw syscall 279), writes the bytes, seals (`F_SEAL_WRITE|SHRINK|GROW|SEAL`). This avoids executing an `app_data_file` (SELinux).
3. Builds namespace `xenia_turnip_ns` (isolated|shared, parent = the `sphal` exported namespace, search path `/vendor/lib64:/system/lib64:<driver dir>:<nativeLibraryDir>`) so Turnip's vendor `DT_NEEDED` (`libcutils`, `libhardware`, `libsync`) resolve.
4. `android_dlopen_ext(<soname>, RTLD_LOCAL|RTLD_NOW, {USE_LIBRARY_FD|USE_NAMESPACE})`; if that returns null it **retries with the memfd only** (no namespace).
5. `dlsym("vkGetInstanceProcAddr")` must resolve, else the handle is closed and `DRIVER_LOAD_FAILED` is returned.

The loader emits **no logs and does not report which attempt (namespace or memfd-only) succeeded**; from the outside you can only see the final status.

**Where the files live (`AppContainer` → `filesDir/drivers`, native extract root; id from `user-turnip-<first 12 hex of ZIP SHA-256>` because the bundled import passes no id hint):**
`/data/data/com.xenia.fold7/files/drivers/user-turnip-27e400a39cae/vulkan.ad08xx.so` plus `.driver-registry.json` in `files/drivers/`. Confirm the exact directory name with the `ls` below instead of trusting this derivation.

**Steps**
1. Open **Drivers**. A row for the bundled driver should appear (display name from the manifest: "Mesa Turnip A8xx (v26.0.0-rc08, Vulkan 1.4.335, Adreno 830)"), with a badge. Expected badge: **Verified** (the digest is pinned, so "Hash pending pin" must **not** appear; if it does, record it).
2. Leave **TU_DEBUG=sysmem fallback** **off** for the first run.
3. Tap **Use and test** on the bundled driver. A Verified driver activates immediately (an Unverified one shows a confirmation dialog first).
4. Read the message: `Driver initialised: <display name>` = success; `Driver failed (<STATUS>); rolled back to <id>` / "no known-good driver to roll back to" = failure.
5. Collect evidence while the app is still in the foreground:

```bash
adb shell run-as com.xenia.fold7 ls -laR files/drivers                 # driver dir + vulkan.ad08xx.so (13,046,256 bytes in the pinned ZIP) + .driver-registry.json
adb shell run-as com.xenia.fold7 cat files/drivers/.driver-registry.json
PID=$(adb shell pidof com.xenia.fold7)
adb shell "run-as com.xenia.fold7 grep -E 'xenia_turnip_icd|vulkan[.]ad08xx|memfd:' /proc/$PID/maps"   # debug build only; keep the whole command in one quoted string so the device shell sees the | inside the pattern
adb logcat -d -v threadtime | grep -E "avc: +denied"                  # expect: no lines concerning com.xenia.fold7 / memfd / vulkan.ad08xx
adb logcat -d -v threadtime | grep -iE "linker|dlopen|vulkan\.ad08xx|libvulkan"   # loader complaints, if any
```

**Expected healthy**
- UI: `Driver initialised: …`, badge **Verified**, the row marked **Active**.
- `driver-files.txt` lists `vulkan.ad08xx.so` (13,046,256 B in the pinned ZIP) under the driver directory.
- `/proc/<pid>/maps` contains a mapping whose path mentions `xenia_turnip_icd` (memfd, usually shown as `/memfd:xenia_turnip_icd (deleted)`) and/or `vulkan.ad08xx.so`. Either is a positive signal; neither, while the UI says success, is **inconclusive — record it, do not claim Pass for the memfd detail**.
- **Zero** `avc: denied` lines whose `scontext`/`comm`/`name` concern `com.xenia.fold7`, `memfd` or `vulkan.ad08xx` (`logcat/avc-denied-app-related.txt` is empty). Unrelated system denials from other processes are noise; note but ignore them.

**Failure / rollback signals**
| Signal | Likely stage |
|---|---|
| `Driver failed (DRIVER_LOAD_FAILED)` (-11) and an `avc: denied … memfd` / `execute` line for the app | SELinux blocked the memfd/exec path on this OS build. **Fail**; attach `avc` lines |
| `DRIVER_LOAD_FAILED` with a `linker` line (`dlopen failed`, `library "libcutils.so" not found`, namespace error) | namespace/sphal resolution failed (both the namespace and the memfd-only retry returned null) |
| `DRIVER_LOAD_FAILED` with **no** log lines | `memfd_create` returned an error (syscall blocked) or `vkGetInstanceProcAddr` missing — the loader logs nothing; ask for a debug build with logging before concluding |
| `DRIVER_ELF_INVALID` (-10) / `DRIVER_ZIP_UNSAFE` (-9) / `DRIVER_SHA_MISMATCH` (-8) | package integrity problem (re-install a clean APK). Mismatch is blocked before native is called and shows a red "Mismatch — blocked" badge |
| Process dies during **Use and test** (`Fatal signal`, tombstone) | crash inside the driver or loader. **Fail**; run the collector, `adb logcat -b crash -d` |

**Rollback:** the native layer already rolls the active driver back to the last known-good one on failure. To do it manually: **Drivers → Rollback → "Roll back to last known-good"**. To remove all driver state: `adb shell pm clear com.xenia.fold7` (re-provisions the bundled driver on next launch).

### V2b — `TU_DEBUG=sysmem` verification and fallback

Intent (ADR-0004): bypass Adreno 830 GMEM rendering glitches. **Reality in this build (finding F-1):** the flag is recorded, not exported to the process environment, so Turnip cannot see it. What you *can* verify:

1. **Drivers → GPU fallback → "TU_DEBUG=sysmem fallback"**: switch on. Persisted key `driver.tuDebugSysmem` (`adb shell run-as com.xenia.fold7 cat shared_prefs/<prefs>.xml` — list `shared_prefs/` first; the prefs name is defined in `KeyValueStore.kt`).
2. Tap **Use and test** again (the flag is passed to `xe_turnip_open_vulkan` at load time).
3. **Fully restart the app** (`adb shell am force-stop com.xenia.fold7` then launch) — `xe_rt_init` snapshots the stored flag once — then Thermal → **Export diagnostics ZIP** and read `runtime_info.txt`: `tu_debug_sysmem=true` is the pass for *plumbing*.
4. HUD pill (`SYSMEM` vs `GMEM`) only appears with frames; **not observable in this build**.

**Pass/Fail rule for the sign-off sheet:** *V2b-plumbing* = Pass if step 3 shows `true`. *V2b-effect* = **Blocked** — do not record Pass. If you want an out-of-band experiment on a debuggable build, Android's `wrap.<package>` system property can inject an environment variable into the app process (`adb shell setprop wrap.com.xenia.fold7 "TU_DEBUG=sysmem logwrapper"`, reset with `adb shell setprop wrap.com.xenia.fold7 ""`). That mechanism is **not part of the repo and not verified here**; use it only to learn whether the driver reacts, and report as exploratory.

**Fallback if the driver misbehaves with GMEM** (once frames exist in a later build): enable the toggle, **Use and test**, restart, re-test; if the glitch persists, the toggle is not effective (F-1) — escalate rather than keep toggling.

---

## V3 — Live `SIGSEGV`/write-watch signal handler stability (`CR-B1` Bionic LP64 `sigaction` fix)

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

*V3b — on device, "no crash" stability (this APK):* run the app through V1, V2, V5–V7 and a 10-minute idle/foreground-background cycle (`adb shell input keyevent KEYCODE_HOME`, reopen, rotate/fold). Then:
```bash
adb logcat -b crash -d -v threadtime | grep -E "Fatal signal|SIGSEGV|SIGBUS|com\.xenia\.fold7"
adb logcat -d -v threadtime | grep -E "Fatal signal|SIGSEGV|SIGBUS"
adb shell dumpsys dropbox --print data_app_native_crash | grep -A5 com.xenia.fold7
```
**Healthy:** no `Fatal signal 11 (SIGSEGV)` / `SIGBUS` for `com.xenia.fold7`, no `data_app_native_crash` dropbox entry for the package. **This proves only that the shipped native code does not crash on the device**; it does **not** exercise the handler because nothing installs it.

*V3c — live handler (requires a build that links the Xenia core and calls `xe_exc_install_trampoline`):* **Blocked in this APK.** When such a build exists, expected: install returns 0 (`XE_STATUS_OK`), a deliberate write to a write-watched guest page is handled (no tombstone; `xe_ww_drain_ranges` returns that page range; stride equals the 16 KiB host page), and a fault *outside* the guest range still produces a normal tombstone via the chained previous handler. **CR-B1 regression signature:** `Fatal signal 11 (SIGSEGV)` whose `fault addr` lies inside the guest arena on the first guest write after trampoline install; or `sigaction` failing at install (`STATUS_IO_ERROR` -5).

Do **not** use `kill -SEGV <pid>` as a handler test: its `si_addr` is outside the guest range, so it only proves the "unhandled → re-raise" path (and kills the app).

---

## V4 — ADPF / Thermal tier transitions

**Code facts (`adpf_governor`, `xe_rt_*`):** headroom thresholds — **T1 (Warm)** enter ≥ 0.80, exit < 0.70; **T2 (Throttled)** enter ≥ 0.95, exit < 0.85; **Thermal Mode** shifts all four thresholds 0.10 earlier; minimum dwell 30 s before stepping down, recovery one tier at a time. Tier targets: T0 = base target (initialised to 30 FPS, 6 worker threads), T1 = ≤ 24 FPS / 4 threads / HUD downsample 2, T2 = ≤ 20 FPS / 2 threads / HUD downsample 4. HUD labels: Cool T0 / Warm T1 / Throttled T2. Headroom comes from `AThermal_getThermalHeadroom` through the NDK ADPF bridge, which (like the frame hook) has **no caller in this APK**.

**Steps that work in this APK (V4a):**
1. **Thermal → "Thermal governor" → Thermal Mode** switch: turn on. Expect the text "On: the thermal ladder engages earlier and the frame-rate target is capped for long sessions." The line "Saved. It will apply when a game session starts." only appears if the native call returns `NOT_INITIALIZED` (`pendingUntilSession`); with the runtime initialised (V1: "Runtime: initialised") it is **not** expected. Turn off again: "Off: Standard. The governor still protects the device."
2. Plug in the charger (USB). Within a few seconds the **"Reduce charging heat"** guidance card should appear (Samsung wording mentions "Pause USB Power Delivery"); **Dismiss** hides it, **Don't show again** persists (`thermal.guidance.dontShowAgain`) and a **Show charging-heat guidance again** button replaces it.
3. Record the OS thermal baseline: `adb shell dumpsys thermalservice` (collector: `dumpsys/thermalservice.txt`). Note the current thermal status and skin/battery temperatures.
4. **Thermal → Native runtime card:** "ADPF: no frames yet (start a title)" is the expected text.

**Pass (V4a):** toggle + persistence + guidance card behave as above and nothing crashes. **V4b (tier T0→T1→T2→T0 transitions with dwell/hysteresis): Blocked** — needs frames from the core. When available: run a ≥ 15-minute session with the collector's `dumpsys thermalservice` before/during/after, export the diagnostics ZIP, and use `xenia-telemetry report` → "Thermal Transitions", "Time in T0/T1/T2" (see the telemetry runbook). The 38–43 °C skin-temperature calibration of the 0.80/0.95 thresholds (FR-THM-4) remains a separate, device-only calibration.

**Failure signals:** Thermal Mode toggle does not persist after force-stop/relaunch; guidance card never appears while charging (or appears with non-Samsung wording on a Samsung device); any crash while toggling.

---

## V5 — Cover / Flat / Flex posture transitions

**Code facts (`PostureMapper`, `GameLayoutPlanner`, `ShellLayout`):**
- Posture is computed from the **maximum window metrics of the display** plus the Jetpack WindowManager folding feature.
- Hinge present: half-opened **and** horizontal fold line → **Flex (tabletop)**; any other folding feature (flat, or half-opened with vertical "book" fold) → **Flat**.
- No hinge feature: smallest side of the display < **600 dp** → **Cover**; otherwise **Flat**. (The 600 dp threshold is a heuristic marked unverified on device.)
- **Flex split** (Thermal → Display → **Flex split**, default **on**): in Flex posture the window is split — content in the upper band, a synthesised 32 dp hinge safe band + 8 dp clearance, and the lower band with the navigation bar (and, on Play, a "Controls (Flex)" pane: "On-screen controls arrive with the input milestone."). With the switch off the layout stays full-screen even half-open.
- Navigation: compact width (cover) → bottom bar; ≥ 600 dp → rail; the inner display (~856 dp) is "Expanded"/two-pane only if ≥ 840 dp (larger display size/font scale can drop it to Medium).
- The posture is pushed to native via `xe_rt_update_surface` only while the Play surface is attached. There is **no on-screen posture label** (`postureLabel()` exists but is not displayed).

**Steps** (keep the app open on **Play** for the Flex step, otherwise on any tab):
1. **Cover:** fold the phone closed, wake the cover display, open the app. Expect bottom navigation bar, single column, no rail.
2. **Flat:** unfold fully. Expect navigation rail on the side; Play full-bleed; letterboxed 16:9 game box, never stretched.
3. **Flex:** half-fold into tabletop (hinge horizontal, ~90–120°). With **Flex split** on, expect: content confined to the upper half, an empty 32 dp band at the hinge, navigation bar in the lower half (and "Controls (Flex)" when on Play). Turn **Flex split** off → full-screen again.
4. Repeat transitions Cover→Flat→Flex→Flat→Cover 3× quickly and slowly; rotate in Flat; split-screen the app on the inner screen (must **not** be mistaken for Cover: 428 dp window on a ~856 dp display).
5. Evidence per posture: `adb exec-out screencap -p > V5-<posture>.png` (inner display) and the collector's `dumpsys/device_state.txt` (current device state/fold state as the platform reports it; best effort — Samsung may restrict it). Optional: `adb shell wm size` / `adb shell dumpsys window displays | grep -iE "mBaseDisplayInfo|fold"`.

**Expected healthy:** layout changes immediately without restart (the activity declares `configChanges` for orientation/screenSize/layout/density/uiMode), no relayout loop, no crash, game box stays 16:9 letterboxed, nothing focusable inside the hinge band.

**Failure signals:** Cover display treated as Flat (rail on a narrow cover) or Flat treated as Cover; Flex not triggering at tabletop or triggering on a book-style (vertical hinge) fold; controls overlapping the hinge; activity recreated (state lost) on fold; crash/ANR (`logcat/filtered-crash-linker.txt`).

---

## V6 — Gamepad input routing

**Code facts (`GamepadEventRouter`, `MainActivity`, `ControllerScreen`):** the activity's `Window.Callback.dispatchKeyEvent` hands key events to `GamepadEventRouter`; it forwards (and **consumes**, returns true) only when **enabled** (= the Play surface is attached), the event `source` is GAMEPAD/JOYSTICK, and the key is not reserved (`BACK`, `HOME` and similar system keys are never bound). ACTION_DOWN with `repeatCount==0` → `xe_input_push_key(0, keyCode, true)`; ACTION_UP → false; joystick motion events push the 10 axes (X, Y, Z, RZ, LTRIGGER, RTRIGGER, BRAKE, GAS, HAT_X, HAT_Y) via `xe_input_push_motion` to player 0. The Controller screen only lists devices, remaps and deadzones; there is **no on-screen "button pressed" indicator** and no native state readout in the UI.

**Steps**
1. Pair a Bluetooth gamepad (or plug a USB-C pad). **Controller** screen → "Connected controllers" must list it (empty state: "None detected. Connect a gamepad over USB-C or Bluetooth.").
2. `adb shell dumpsys input | grep -iE -B2 -A8 "gamepad|joystick"` (collector: `dumpsys/input-head.txt`) — device present with sources including `gamepad`/`joystick`. Raw events on the host: `adb shell getevent -il` then press buttons (Ctrl-C to stop).
3. **Remap:** on Controller tap **Remap** for a button, "Press a button for <X>" → press a pad button → mapping applied; pressing the same physical button for a second target shows the conflict dialog ("Swap with <existing>" / "Cancel"); BACK/HOME are never accepted as bindings. **Reset** per button and **Reset everything to default** restore defaults. Adjust a deadzone slider and relaunch: it persists.
4. **Routing:** go to **Play**. With the pad, press A/B/X/Y and the D-pad; the Compose UI must **not** react (no focus movement/selection) because the router consumed the events. Go back to **Library**: the same buttons now navigate the UI (router disabled). Move both sticks on Play: no crash/ANR.
5. **Disconnect:** switch the pad off while on Play. Toggle **"Pause when a controller disconnects"** (description: "Otherwise inputs neutralize and a toast appears.") and repeat; verify the toast/pausing behaviour matches the setting.

**Expected healthy:** pad listed with its name; remap/conflict/reset work and persist; Play consumes pad input; Library does not; no crash.
**Failure signals:** pad not listed though `dumpsys input` shows it; pad input navigates the Compose UI while Play is attached; pad input ignored everywhere; remap accepts BACK/HOME; crash on disconnect (`logcat/filtered-crash-linker.txt`).
**Limit:** native receipt of the key/axis values (`xe_input_poll_state`) is not displayed anywhere in this APK, so "reaches native" is inferred from the UI consuming the events, not observed. Record that nuance on the sheet.

---

## V7 — SAF ROM picker (read-only tree grant, no copy)

**Code facts (`TreePicker.kt`, `LibraryViewModel`, `SafFdHandoff`, `TitleScanner`):** **Library → Add folder** launches `ACTION_OPEN_DOCUMENT_TREE` with read + persistable + prefix grants (never write), `takePersistableUriPermission(READ)`, then a depth-limited (6) / entry-capped (5,000) scan that lists files by extension `.iso` / `.xex` (GOD packages are not enumerated). Per title: **Open file (no copy)** opens a read-only `ParcelFileDescriptor`, detaches the fd and registers it with native (`xe_saf_register_fd`); **Launch** then calls `xe_rt_launch_title` (a stub that records the URI). Titles are never copied into app storage; the app has no storage permission.

**Do not put copyrighted content in this test.** Use your own legally owned dumps if you wish, or a synthetic placeholder:
```bash
dd if=/dev/zero of=/tmp/xf7-synth.iso bs=1M count=8 2>/dev/null
adb shell mkdir -p /sdcard/XF7Test && adb push /tmp/xf7-synth.iso /sdcard/XF7Test/synthetic.iso
```

**Steps**
1. **Library → Add folder** → pick `XF7Test` (or your games folder) → confirm the grant in the system picker. The empty state "No folders yet. Pick the folder that holds your own game files; access is read-only and remembered." disappears; the folder is listed under **Folders** with a **Remove** button.
2. The scan lists `synthetic.iso` as "ISO · 8 MB"-style (format label · size). **Rescan** works.
3. **Open file (no copy)** → message "<name> ready (<N> bytes, no copy)". For an unreadable file expect "Unreadable: …".
4. **Launch** → "Launched <name>" (stub; no game starts — expected in this build).
5. **Persistence:** reboot the phone (`adb reboot`), reopen the app: the folder is still listed and rescans without re-prompting (persisted grant). Then **Remove** the folder; it disappears and the grant is released.
6. Confirm no broad storage access: `adb shell dumpsys package com.xenia.fold7 | grep -E "permission"` shows no `READ/WRITE_EXTERNAL_STORAGE`, `MANAGE_EXTERNAL_STORAGE`, `INTERNET`.

**Expected healthy:** as above. **Failure signals:** picker does not open or returns without a listing; "Unreadable: … has no known size" for a normal file (provider returned no size); grant lost after reboot; folder not removable; any crash during scan of a large tree (hang/ANR).

---

## V8 — Combined stability soak (optional but recommended)

Run Library → Drivers (Use and test) → Thermal (export ZIP) → Controller → Play for 15 minutes with fold/unfold cycles, then run the collector. Healthy: `SUMMARY.txt` shows `fatal_signal_lines=0`, `avc_denied_app_related=0`, process still alive (`pid=` present), `dumpsys meminfo com.xenia.fold7` without runaway growth (record Native Heap and TOTAL PSS at start and end).

---

## 7. Evidence collector quick reference

```bash
scripts/ops/adb-collect-diagnostics.sh --help
scripts/ops/adb-collect-diagnostics.sh --clear-logcat                 # before a scenario
scripts/ops/adb-collect-diagnostics.sh -o ./xf7-evidence/V2 --tar      # after a scenario
ANDROID_SERIAL=<serial> scripts/ops/adb-collect-diagnostics.sh         # when several devices are attached
```

Output `xf7-diag-<serial>-<UTC>/`: `SUMMARY.txt` (device facts, `avc_denied_total`, `avc_denied_app_related`, `fatal_signal_lines`, ZIPs pulled), `device/`, `logcat/` (`logcat-all.txt`, `filtered-xenia.txt`, `filtered-gpu-vulkan.txt`, `filtered-avc.txt`, `avc-denied-app-related.txt`, `filtered-crash-linker.txt`, `logcat-crash.txt`), `dumpsys/` (`thermalservice`, `meminfo`, `gfxinfo`, `package`, `device_state`, `input-head`, dropbox crash dumps), `app/` (`pid.txt`, `proc-maps-turnip.txt`, `driver-files.txt`, `driver-registry.json` — **debuggable builds only**), `diagnostics/` (pulled `xenia-diagnostics-*.zip`). Exit codes: 0 ok, 1 usage, 2 adb/device problem, 3 cannot create bundle.

## 8. Reference: failure signal tables

**XeStatus codes you can see in the UI (`xenia_android_ffi.h`):** 0 OK, -1 INVALID_ARG, -2 NOT_INITIALIZED, -3 ALREADY_INITIALIZED, -4 OUT_OF_MEMORY, -5 IO_ERROR, -6 PERMISSION_DENIED, -7 JIT_WX_MAPPING_DENIED, -8 DRIVER_SHA_MISMATCH, -9 DRIVER_ZIP_UNSAFE, -10 DRIVER_ELF_INVALID, -11 DRIVER_LOAD_FAILED, -12 CACHE_CORRUPT, -13 CACHE_STORAGE_LOW, -14 RING_FULL, -15 RING_EMPTY, -16 AUDIO_STREAM_DISCONNECTED, -17 UNSUPPORTED_PLATFORM_API, -99 INTERNAL_ERROR.

**Findings from grounding (report to Engineering Director; none is fixed by this runbook):**

| ID | Finding | Evidence | Effect on sign-off |
|---|---|---|---|
| F-1 | `TU_DEBUG=sysmem` is recorded (atomic flag + telemetry) but never exported to the environment, so Turnip cannot see it; ADR-0004 says the loader "sets/clears TU_DEBUG". | `turnip_loader::apply_tu_debug_env` stores an `AtomicBool`; no `setenv` anywhere; `is_tu_debug_sysmem_enabled` has no non-test reader | V2b-effect cannot Pass |
| F-2 | Exported `telemetry.json` session block is the default: `device_model "host-ci-synthetic-runner"`, `verification_status "host_simulated"`, `driver_status "Verified"`, `driver_sha256 000…0`, `audio_mode AAudioExclusiveLowLatency` — only `host_page_size_bytes`, `driver_name` (= active driver id), `tu_debug_sysmem` are set by `xe_rt_init`. | `xe_rt_init`, `SessionMetadata::default()` | Exports from the phone must not be trusted for provenance; see telemetry runbook §3.3 |
| F-3 | No Xenia core call sites: `xe_rt_on_frame_presented`, `xe_adpf_ndk_*`, `xe_exc_install_trampoline`, `xe_aaudio_start` are only reachable from patched upstream code, not from this APK. | grep of `app/`, `emulator-core/src/main/kotlin`, `cpp/bridges` | V3c and V4b are Blocked |
| F-4 | No logcat tags/log calls in app or native code. | no `Log.*`, no `__android_log_*` | failures must be inferred from system tags |
| F-5 | The page-size warning list accepts 4096. | `NativeRuntimeProbe.ALLOWED_PAGE_SIZES` | read the value, do not rely on the absence of a warning |
| F-6 | No PGO-instrumented build recipe or `-PxeniaPgoProfdata` Gradle property exists (ADR-0006 mentions it). | grep of `*.kts`/`*.properties`/`*.cmake` | see telemetry runbook section 7 |

## 9. Sign-off sheet (copy it, fill it in on the day, keep it with the evidence bundles)

Device serial: ____________  Model (`ro.product.model`): ____________  Android (`release` / `sdk`): ______ / ______  `getconf PAGESIZE`: ______
APK SHA-256: ________________________________________________  Tester: ____________  Date (America/New_York): ____________

| ID | Item | Can reach Pass with this APK? | Evidence to attach | Result (Pass / Fail / Blocked) | Notes |
|---|---|---|---|---|---|
| P1–P4 | Device facts (adb, SDK ≥ 35, arm64, PAGESIZE 16384) | Yes | terminal log | | |
| P5–P7 | Host audit (16 KiB ELF, zipalign, SHA-256) | Yes | audit output | | |
| I1–I3 | Install, first launch, permissions | Yes | install output, screenshot | | |
| V1 | 16 KiB page size: card shows `Host page size: 16384 B (16 KiB)`, no warnings, ZIP `host_page_size_bytes=16384` | Yes | card screenshot, `runtime_info.txt` | | |
| V2 | Turnip A8xx v26.0.0-rc08 loads (`Driver initialised`, driver files, memfd mapping, **zero app-related avc denials**) | Yes (load only) | UI screenshot, `app/driver-files.txt`, `proc-maps-turnip.txt`, `avc-denied-app-related.txt` | | |
| V2b-plumbing | `tu_debug_sysmem=true` in `runtime_info.txt` after toggle + restart | Yes | ZIP | | |
| V2b-effect | `TU_DEBUG=sysmem` changes driver behaviour | **No — Blocked (F-1)** | — | Blocked | |
| V3a | `CR-B1` static: symbols exported, `cargo test -p exception_bridge` | Yes (host) | command output | | |
| V3b | No SIGSEGV/SIGBUS tombstones over the soak | Yes | `fatal_signal_lines=0`, dropbox empty | | |
| V3c | Live handler / write-watch dirty-page routing | **No — Blocked (F-3)** | — | Blocked | |
| V4a | Thermal Mode toggle persists; charging-heat guidance | Yes | screenshots | | |
| V4b | ADPF T0→T1→T2 transitions with hysteresis/dwell | **No — Blocked (F-3)** | — | Blocked | |
| V5-Cover | Cover posture layout | Yes | screenshot | | |
| V5-Flat | Flat posture layout | Yes | screenshot | | |
| V5-Flex | Flex tabletop split + hinge band; Flex split switch | Yes | screenshot | | |
| V5-Trans | Repeated transitions, no recreate/crash | Yes | collector bundle | | |
| V6 | Gamepad listed, remapped, consumed on Play (native receipt inferred) | Partial | `dumpsys/input-head.txt`, screenshots | | |
| V7 | SAF tree grant, scan, open (no copy), persistence after reboot, removal | Yes | screenshots, `dumpsys package` | | |
| V8 | 15-minute soak, no crash, no app-related avc, stable PSS | Yes | collector bundle | | |

Overall verdict: ☐ Proceed to Gate 4 ☐ Proceed with Blocked items accepted ☐ Do not proceed — reason: ______________________________

## 10. Abort / rollback

| Situation | Action |
|---|---|
| Driver fails or crashes the app | Drivers → **Roll back to last known-good**; if the app cannot start: `adb shell pm clear com.xenia.fold7` |
| Any scenario leaves the app in a bad state | `adb shell am force-stop com.xenia.fold7`, relaunch; else `adb shell pm clear com.xenia.fold7` (wipes drivers, prefs, SAF grants held by the app) |
| Abandon the sideload entirely | `adb uninstall com.xenia.fold7` (removes app data, extracted drivers and exported ZIPs under `Android/data/com.xenia.fold7/`) |
| You changed Auto Blocker / Play Protect | restore the setting and note it on the sheet |
| Synthetic test files | `adb shell rm -r /sdcard/XF7Test` |

Nothing in this runbook modifies system partitions, requires root, or writes outside the app sandbox and `/sdcard/XF7Test`.
