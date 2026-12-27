# ADR-0013: Turnip Through libadrenotools, Sustained-30 Mode & Driver Pipeline-Cache Persistence

- **Status:** Accepted (owner decision 2026-12-25: vendor libadrenotools). Decisions 1 to 6 are implemented on branch `fable/m5-perf-60fps` (uncommitted). [Amendment 1](#amendment-1-2026-12-25-review-outcomes-trust-boundary-and-known-limits) records review outcomes and is implemented too, except one known gap (a crash after the probe is not guarded). Nothing in this ADR is verified on a Galaxy Z Fold 7.
- **Date:** 2026-12-25
- **Inputs:** [ADR-0004](0004-turnip-loader-and-driver-distribution.md), [ADR-0011](0011-emulator-host-and-vulkan-loader-baseline.md), [ADR-0012](0012-external-rust-crate-policy.md), [`m4-verification.md`](../m4-verification.md) sections 4, 8 and 9, [`perf-60fps.md`](../perf-60fps.md) row G-9, `third_party/patches/xenia/README.md`, upstream `bylaws/libadrenotools` and `bylaws/liblinkernsbypass` source (read at the pins below), the bundled driver package `app/src/main/assets/drivers/turnip-a8xx-pinned.zip`.
- **Amends:** ADR-0004 (Amendment 1) and ADR-0011 (Amendment 1).
- **Contract:** [`contracts/ffi/turnip-adrenotools-and-sustained-30.md`](../contracts/ffi/turnip-adrenotools-and-sustained-30.md).

## Owner goal and honest scope

The owner asked to "enable the Turnip driver to work and bypass all the limiting of the GPU for consistent 30 FPS on every game loaded". This ADR delivers three things that serve that goal and states what it cannot do:

1. **Turnip can be selected and actually loaded**, through a vendored, pinned and patched libadrenotools. Whether Turnip renders correctly or faster on the Fold 7's Adreno 830 is unverified on device.
2. **The app stops lowering its own frame cap below 30 FPS** when the user turns on the opt-in *Sustained 30* setting.
3. **The driver's pipeline cache survives the process restart**, so a title stops recompiling every pipeline at every launch.

What this ADR does not and will not do:

- **Android's thermal limits stay in force.** CPU and GPU clock caps, thermal status levels and thermal shutdown belong to the kernel, the thermal HAL and the vendor's thermal service. Changing them needs root. This app has no root path and will not try one: no `setprop` outside `debug.xf7.*`, no sysfs writes, no KGSL power ioctls, no `adrenotools_set_turbo`.
- **"Consistent 30 FPS on every game" cannot be promised.** The one phone measurement on record is CPU-bound and thermally capped: the busiest guest thread is about 97% busy at 24 FPS, and after repeated launches the system capped the clocks as low as 960 / 1017 MHz, where the title ran at 19.7 FPS ([`m4-verification.md`](../m4-verification.md) 8.2 and 8.5). The app can raise its own cap; it cannot make the processor faster than Android allows.
- **"Bypass all the limiting of the GPU" maps to one thing the app controls:** the app's own governor, which lowers the frame cap to 24 FPS (Warm) and 20 FPS (Throttled) and votes for that display rate (`crates/adpf_governor/src/lib.rs`, the `step` tier match). Sustained 30 removes that down-throttling below 30. Everything else that limits the GPU is the operating system's.

## Context

1. **Turnip cannot load today.** The bundled package's library `vulkan.ad08xx.so` is a Mesa Vulkan HAL module: SONAME `libvulkan_freedreno.so`, one exported dynamic symbol `HMI`. A HAL module is loaded by the Android Vulkan loader; it is not a loader itself and does not implement `VK_KHR_surface`, `VK_KHR_android_surface` or `VK_KHR_swapchain` (ADR-0011, context 4). Its `DT_NEEDED` entries are `libcutils.so`, `libhardware.so`, `liblog.so`, `libnativewindow.so`, `libsync.so`, `libm.so`, `libz.so`, `libdl.so` and `libc.so`. `libcutils.so`, `libhardware.so` and `libsync.so` are not visible from an app's class-loader namespace. The one recorded attempt, on the **Android emulator** (not the phone), failed exactly there: `dlopen failed: library "libcutils.so" not found: needed by /memfd:xenia_turnip_icd (deleted) in namespace clns-9` ([`m4-verification.md`](../m4-verification.md) section 4). No custom driver has been run on the phone (section 6).
2. **libadrenotools solves this the established way.** `adrenotools_open_libvulkan()` loads a private copy of `/system/lib64/libvulkan.so` (SONAME patched, staged in a `memfd`) into a namespace whose search path is the app's `nativeLibraryDir`, with a hook library (`libmain_hook.so`, which needs `libhook_impl.so`) that replaces `android_dlopen_ext` and `android_load_sphal_library` for that copy. When the loader asks for its HAL module, the hook creates a namespace parented to the `sphal` namespace the loader passed in (so `libcutils.so` and friends resolve) and loads the custom driver from `customDriverDir` by name. The returned handle is a real loader: it exports `vkGetInstanceProcAddr` and implements surface and swapchain. This is the hooked loader ADR-0011 named as missing.
3. **libadrenotools facts that constrain the design** (upstream `8fae8ce`, `src/driver.cpp`, `src/hook/hook_impl.cpp`, `include/adrenotools/driver.h`):
   - `hookLibDir` must equal `ApplicationInfo.nativeLibraryDir`, so the hook `.so` files must be extracted at install: `useLegacyPackaging = true` (already set in `app/build.gradle.kts`) is now load-bearing.
   - `customDriverDir` must be a real, app-private directory; the library `stat()`s `customDriverDir + customDriverName` by plain string concatenation, so the directory string must end in `/`.
   - On API 29 and later `tmpLibDir` is ignored (it uses `memfd`).
   - **When the custom driver fails to load, the hook silently falls back to the device's own driver** (`hook_android_dlopen_ext: falling back!`) and `adrenotools_open_libvulkan` still returns a valid handle. A non-null handle therefore proves nothing; only the driver properties of a created instance do.
   - `HookImplParams` holds `std::string` members and crosses from `libadrenotools.so` into `libhook_impl.so`, so all three libraries must be built in one CMake build with one STL (`c++_static`, as the wrapper uses).
4. **Upstream liblinkernsbypass (`aa39758`) breaks this repository's rules and newer Android:**
   - Its `__attribute__((constructor))` runs at library load for every user, walks `dlopen`'s machine code for a `BL` with no bound, and calls `mprotect(..., PROT_WRITE | PROT_READ | PROT_EXEC)` twice. The second call passes the address of a **local variable** (`&loader_dlopen`), so it makes a **stack page RWX** instead of removing BTI from the call target. This violates `EC-3` (never create an RWX mapping).
   - On Android 17 internal builds this constructor crashes apps at start with `SIGILL` in `libdl.so` (BTI): PPSSPP turned custom drivers off on API 37+ for that reason ([hrydgard/ppsspp#23017](https://github.com/hrydgard/ppsspp/pull/23017)); GameNative patched it ([utkarshdalal/GameNative#2520](https://github.com/utkarshdalal/GameNative/pull/2520), which reports Turnip loading through adrenotools on an Adreno 830 handheld on Android 15).
   - The fix is open upstream and unmerged: [bylaws/liblinkernsbypass#6](https://github.com/bylaws/liblinkernsbypass/pull/6) (head `6b3451824a4cc7a2859f3b2306661987d522c5e6`: resolve on first use, `PROT_READ | PROT_EXEC` only, BTI removed from the real target page, scan bounded to 32 instructions) and its companion [bylaws/libadrenotools#27](https://github.com/bylaws/libadrenotools/pull/27) (draft, head `2b227dd57b39e5ff29112e734ea05458b21161cf`: `libhook_impl.so` checks `linkernsbypass_load_status()` before use). Upstream libadrenotools has had no commit since 2024-09-10.
   - `src/bcenabler.cpp` maps an anonymous RWX page; it is not needed (BCn patching of the Qualcomm blob).
   - Page size: upstream already uses `getpagesize()` (no `PAGE_SIZE`, no `4096`), so it builds with NDK r29's flexible page sizes.
5. **The phone.** The verification record lists `SM-F966U`, **Android 17 (API 37)**, 4 KiB kernel pages ([`m4-verification.md`](../m4-verification.md) section 8); the brief for this work says Android 16. The design must hold on API 36 and 37.
6. **The bundled driver** (read from the pinned ZIP, SHA-256 `27e400a3…3bd`): version strings `Mesa 26.0.0-devel (git-9a720fe0e4)` and `turnip Mesa driver`; chip strings `FD830` and `FD830v2` are present; `meta.json` says `"name": "Turnip A8XX Draft"`, `"description": "A8xx support MR with A830/UBWC-on-KGSL hacks"`, `"driverVersion": "Vulkan 1.4.335"`, `"libraryName": "vulkan.ad08xx.so"`; all `PT_LOAD` segments are 16 KiB aligned; `PT_GNU_STACK` is RW. ADR-0004 describes the package as Mesa "26.3.2+, commit >= `901c006e`"; the binary says `26.0.0-devel`, and whether `9a720fe0e4` contains `901c006e` was not checked (no Mesa tree here).
7. **Performance evidence.** CPU-bound and thermally capped (point 2 of the scope above). The graphics command thread spent 27% of a core in the kernel in the opening scene and 68 to 82% in a later scene (8.2, 8.6), which may be driver overhead that Turnip changes; that is unmeasured. During play, 10 draws waited 65 to 855.5 ms for pipelines to compile (section 9).
8. **The driver pipeline cache is never saved.** Upstream loads `<TITLEID>.vk.bin` from `GetShaderStorageLocalRoot(cache_root)` in `VulkanPipelineCache::InitializeShaderStorage` (`vulkan_pipeline_cache.cc:2745-2773`) and writes it only in `ShutdownShaderStorage` (`src/xenia/gpu/vulkan/vulkan_pipeline_cache.cc:2943-2966` on the patched-P19 tree). `xe_host_stop` returns `XE_STATUS_RESTART_REQUIRED` and the app kills the process (ADR-0011 decision 5), so `ShutdownShaderStorage` never runs. The shader and pipeline *descriptions* (`.xsh`, `.xpso`) are flushed during play by the storage writer, so each launch re-creates every stored pipeline through `vkCreateGraphicsPipelines` with an empty driver cache: a full driver compile at every launch, on the CPU that is already the bottleneck. The existing write is also not atomic (`"wb"` in place).
9. **The governor's worker-thread output is unused.** `XeFramePacingTarget::max_worker_threads` (6 / 4 / 2 by tier) is computed, but the host reads only `target_fps` and `thermal_tier` (`host.cc`, the frame-report block after `xe_rt_on_frame_presented`). Upstream reads `vulkan_pipeline_creation_threads` once, in `VulkanPipelineCache::Initialize`, and sizes its creation queue then.

## Decision

### 1. Vendor libadrenotools, patched, as three separate shared libraries

1. **Location and pins.** `third_party/libadrenotools/` holds a copy of `bylaws/libadrenotools @ 8fae8ce254dfc1344527e05301e43f37dea2df80` and its submodule `bylaws/liblinkernsbypass @ aa3975893d83ef1bc84c321ec60c65fbf1287887`, restricted to the files the build uses:
   - `LICENSE` (libadrenotools, BSD-2-Clause), `include/adrenotools/driver.h`, `include/adrenotools/priv.h`, `src/driver.cpp`;
   - `src/hook/hook_impl.cpp`, `src/hook/hook_impl.h`, `src/hook/hook_impl_params.h`, `src/hook/kgsl.h`, `src/hook/main_hook.c`;
   - `lib/linkernsbypass/LICENSE` (BSD-2-Clause), `lib/linkernsbypass/android_linker_ns.cpp`, `android_linker_ns.h`, `elf_soname_patcher.cpp`, `elf_soname_patcher.h`.

   Not copied: `src/bcenabler.cpp`, `src/bcenabler_patch.s`, `gen/`, `src/hook/file_redirect_hook.c`, `src/hook/gsl_alloc_hook.c`, `tools/`, upstream `CMakeLists.txt` files. The copied sources are committed **with the patches below already applied**.
2. **Patches**, kept as files in `third_party/libadrenotools/patches/` and listed in `third_party/libadrenotools/README.md` with the upstream pins and a re-vendor procedure (clone both pins, copy the file list, `git apply` the patches, `diff -r` against the tree must be empty):
   - `0001-linkernsbypass-resolve-on-first-use.patch`: the content of liblinkernsbypass#6 at `6b3451824a4cc7a2859f3b2306661987d522c5e6`.
   - `0002-hook-impl-check-load-status.patch`: the content of libadrenotools#27 at `2b227dd57b39e5ff29112e734ea05458b21161cf`.

   After both patches, the vendored tree contains no `PROT_WRITE` combined with `PROT_EXEC` and no library constructor. When upstream merges both PRs, re-pin to the merge commits and delete the patch files. Amendment 1 adds this repository's own patch `0003-linkernsbypass-seal-memfd-and-check-errors.patch`; it must be regenerated against new pins.
3. **Build.** A new `third_party/libadrenotools/CMakeLists.txt` (this repository's, not upstream's) defines three `SHARED` targets and nothing else:
   - `adrenotools` → `libadrenotools.so`: `src/driver.cpp` + the linkernsbypass sources; links `android`, `dl`, `log`; `-Wl,--exclude-libs,ALL`.
   - `hook_impl` → `libhook_impl.so`: `src/hook/hook_impl.cpp` + the linkernsbypass sources; links `android`, `dl`, `log`; hidden visibility preset; `-Wl,--exclude-libs,ALL`; **no** `-z global` (see the Android 11 data-symbol collision in Risks).
   - `main_hook` → `libmain_hook.so`: `src/hook/main_hook.c`; links `hook_impl`; `-Wl,-z,global` as upstream.

   `emulator-core/src/main/cpp/CMakeLists.txt` adds the directory **after** `include(cmake/android-ndk.cmake)`, through a cache path `XENIA_ADRENOTOOLS_DIR` that defaults to the repository-relative `third_party/libadrenotools`, so the three targets inherit `-march=${XENIA_ANDROID_MARCH}` (no SVE), `-ffile-prefix-map`, `-Wl,-z,max-page-size=16384`, `-Wl,-z,common-page-size=16384`, `--build-id=sha1` and `-DANDROID_STL=c++_static`. `xenia_android_core` does **not** link any of them. No Rust crate links them (no ADR-0012 amendment is needed: Rust only `dlopen`s `libadrenotools.so` at run time).
4. **Packaging.** AGP packages the three libraries with `libxenia_android_core.so` under `lib/arm64-v8a/`. `useLegacyPackaging = true` stays and is now required: with it the `.so` files are deflated in the APK and extracted into `nativeLibraryDir` at install, which is the directory libadrenotools uses as `hookLibDir`. Flipping it breaks Turnip: the hooks would not be found and the device's own driver would load instead. `apk_audit.py` gains a check for this (section 6 of this decision).
5. **Gates.** None of the three libraries links `libvulkan.so` (`GATE-C6`): libadrenotools `dlopen`s `/system/lib64/libvulkan.so` at run time through a `memfd` copy, which the audit already treats as allowed. They pass `GATE-C4` and `GATE-C5` like every other library. `GATE-C7` does not apply (they are not under `bridges/`).
6. **Notices.** `THIRD_PARTY_NOTICES.md` gains a section "C and C++ libraries shipped in the APK" with both BSD-2-Clause texts (libadrenotools, Copyright (c) 2021 Billy Laws; liblinkernsbypass, same) and, closing an existing gap, the Mesa MIT notice for the bundled driver.

### 2. Driver loading through libadrenotools (replaces the sealed-`memfd` + `sphal` loader)

1. **Where the driver lives.** Unchanged from ADR-0004's implementation: validated packages are extracted into `<filesDir>/drivers/<driver_id>/` (staging directory `0o700`, atomic rename, library mode `0o500`). These are real files, which libadrenotools requires; nothing is staged in a `memfd` any more. The trust boundary is the app's own UID: only the app can write there.
2. **Who calls libadrenotools.** `turnip_loader` (Rust) gets a module `adrenotools.rs` that replaces `dlopen_turnip_library_with_dir` on Android:
   1. Require `native_lib_dir` to be absolute and to contain `libadrenotools.so`, `libmain_hook.so` and `libhook_impl.so` as regular files; otherwise fail with the reason `hook library <name> is missing from <dir>; the APK must be installed with extracted native libraries`.
   2. Read the entry library, check `is_valid_aarch64_elf`, and compare its SHA-256 with the `library_sha256` recorded at import (decision 4.3); a mismatch fails with `ShaMismatch` and the reason `driver library <name> changed on disk since it was imported`.
   3. `dlopen("libadrenotools.so", RTLD_NOW | RTLD_LOCAL)` (by name: `nativeLibraryDir` is on the app namespace's search path) and `dlsym("adrenotools_open_libvulkan")`. The handle is never closed.
   4. Call it with `dlopenMode = RTLD_NOW | RTLD_LOCAL`, `featureFlags = ADRENOTOOLS_DRIVER_CUSTOM` (`1 << 0`), `tmpLibDir = NULL`, `hookLibDir = <native_lib_dir>/`, `customDriverDir = <filesDir>/drivers/<driver_id>/` (trailing `/` mandatory), `customDriverName = <entry library basename>`, `fileRedirectDir = NULL`, `userMappingHandle = NULL`.
   5. NULL fails with the reason `libadrenotools could not create the hooked Vulkan loader (the linker namespace bypass is unavailable on this Android build, or a hook library failed to load; see logcat tags hook_impl and linkernsbypass)`.
   6. The returned handle must export `vkGetInstanceProcAddr`; it is then stored as the runtime's custom loader handle.

   Every `unsafe` block carries a `// SAFETY:` line (`GATE-C8`). The host (non-Android) build keeps the existing `dlopen(RTLD_LOCAL | RTLD_NOW)` test path.
3. **When it is called.** Once per process, at app start, **before the first title launch**: `RuntimeLifecycle.start()` calls `xe_rt_init`, then, when a custom driver is selected, `xe_turnip_open_vulkan(<active id>, nativeLibraryDir, sysmem)`, then `xe_rt_probe_vulkan_driver` (decision 2.5). A Vulkan loader cannot be unloaded or swapped once a `VkInstance` has used it, so the runtime refuses a second loader choice: after `xe_vulkan_get_injected_handle()` has returned a handle (to patch P1, the host or the probe), `xe_turnip_open_vulkan` returns `XE_STATUS_ALREADY_INITIALIZED` with the reason `a Vulkan loader is already in use in this process; restart the app to change drivers`. Opening the same driver again is idempotent (`XE_STATUS_OK`).
4. **Handle flow.** Unchanged in shape: `xe_vulkan_get_injected_handle()` returns the adrenotools handle when one is open, else the system loader (`dlopen("libvulkan.so")`, opened once). Patch P1 and the host read it as today; `xe_vulkan_get_instance_proc_addr()` resolves from it.
5. **Detecting success.** A non-null adrenotools handle is not proof (context 3). The runtime exports `xe_rt_probe_vulkan_driver`, which asks the host to create a throw-away `VkInstance` through the injected handle, enumerate physical devices, read `VkPhysicalDeviceProperties` and `VkPhysicalDeviceDriverProperties`, destroy the instance, and report the result as JSON. The host does this in a new file `host/host_vulkan_probe.cc` (it already has the Vulkan headers through upstream and `VK_NO_PROTOTYPES`); the stub host returns `XE_STATUS_CORE_NOT_LINKED`.
   - **Success** for a custom driver means `driverID == VK_DRIVER_ID_MESA_TURNIP` (18). The runtime then names the session driver from the probe (`driverName` and `driverInfo`, for example `turnip Mesa driver` / `Mesa 26.0.0-devel (git-9a720fe0e4)` for the bundled package), and the Driver Manager and the HUD show it.
   - **Anything else** while a custom driver was requested, including zero physical devices, a failed `vkCreateInstance`, or another `driverID` (for example 8, `VK_DRIVER_ID_QUALCOMM_PROPRIETARY`, which is what the hook's silent fallback produces), fails with `XE_STATUS_DRIVER_LOAD_FAILED` and a reason that names what was found. The runtime then drops the custom handle, so the title runs on the plain system loader, and the active driver rolls back to none (decision 3.3).
   - At title launch upstream already logs `driverName` and `driverInfo` when it creates its device (`vulkan_device.cc`), which corroborates the probe in logcat.
6. **Fallback rule (ADR-0011 decision 4, kept).** Every failure on this path leaves the Android system loader in use and a reason that names the cause in `xe_rt_last_error`; the Driver Manager shows `Driver not loaded (<reason>); the device's own Vulkan driver stays in use`. There is no silent substitute: the probe catches the hook's own silent fallback.
7. **Kill switch.** `xe_turnip_open_vulkan` refuses with `XE_STATUS_DRIVER_LOAD_FAILED` and the reason `custom drivers are turned off by debug.xf7.custom_driver=0` when that system property reads `0`, using the property reader the thread bins already use. This lets the owner rescue a phone over `adb` without clearing app data.
8. **Not used:** `ADRENOTOOLS_DRIVER_FILE_REDIRECT`, `ADRENOTOOLS_DRIVER_GPU_MAPPING_IMPORT` (patch P9 already disables host-buffer import for Turnip), `adrenotools_set_turbo`, BCn enabling. `TU_DEBUG=sysmem` stays as ADR-0004 implemented it (exported once by `xe_rt_init`).

### 3. Selection, persistence and the restart

1. **Source of truth.** The app's key-value store keeps the driver to use at the next start (`driver.activeId`, the existing `DriverManagerViewModel.KEY_ACTIVE`; empty means the device's own driver). `xe_driver_select` keeps mirroring it into the Rust registry. The Driver Manager lists a "Device driver" entry that clears the selection.
2. **Changing the driver restarts the app.** Selecting a different driver (or the device driver) stores the choice, calls `xe_driver_select` (or nothing for the device driver), and offers "Restart now", which uses the existing `MainActivity.restartProcess()`. A driver is never opened mid-process from the Driver Manager any more; "Use and test" becomes "Use (restarts the app)".
3. **Start-up sequence and crash guard** (`RuntimeLifecycle.start()`, on the lifecycle executor, before `running` is published):
   1. If `driver.pendingId` is set and equals `driver.activeId`, the previous start with that driver ended before it was confirmed (a native crash in the driver or hook): clear `driver.activeId`, store `driver.lastFailure = "The app stopped while starting driver <id>; the device's own driver is in use."`, clear `driver.pendingId`, skip the open.
   2. Otherwise, if `driver.activeId` is not empty: set `driver.pendingId = <id>` (written synchronously, `commit()`), call `xe_turnip_open_vulkan`, then `xe_rt_probe_vulkan_driver`.
   3. On `XE_STATUS_OK` from both, clear `driver.pendingId` and `driver.lastFailure` and store the probe JSON as `driver.lastProbe`.
   4. On any failure, clear `driver.activeId` and `driver.pendingId`, store `xe_rt_last_error()` as `driver.lastFailure`.

   No title can launch before `start()` returns (the runtime additionally enforces decision 2.3).
4. **Rollback target (amends ADR-0004 decision 4).** A failed load rolls back to the device's own driver, not to the "last known-good" Turnip package. `DriverManager::open_with_loader` on failure sets `active_driver_id = None` and persists it; `last_known_good_id` remains as information only.
5. **Deleting or re-importing a loaded driver.** `xe_driver_delete` and an import into an existing `driver_id` return `XE_STATUS_INVALID_ARG` with the reason `driver <id> is loaded in this process; restart the app first` while that driver's library is mapped.

### 4. Validation of imported driver packages (trust boundary: user-imported native code)

An imported driver runs arbitrary native code inside the app process with the app's permissions (the app has no `INTERNET` permission, which limits but does not remove the risk). Everything ADR-0004 decision 4 and its implementation amendment enforce stays: SHA-256 classification (Verified / Unverified with explicit opt-in / Mismatch blocked), Zip Slip and absolute paths, symlinks, duplicate names, at most 32 entries and 64 MiB uncompressed, CRC-32, ELF64 AArch64 with 16 KiB `PT_LOAD` and a non-executable stack, safe `driver_id`, staging plus atomic rename. Added, in `turnip_loader::zip_safe` (safe Rust, unit-tested with synthetic ELF files, no device needed):

1. **One shared library per package.** Exactly one ZIP entry is an ELF file, and it is the entry library (`vulkan.ad08xx.so` or `libvulkan_freedreno.so`). Any other ELF entry fails with `XE_STATUS_DRIVER_ELF_INVALID` and the reason `package carries more than one shared library; only single-library Turnip packages are supported`. The driver namespace's search path is the driver directory, so a second library there could be loaded by name.
2. **HAL module shape.** The entry library must define the dynamic symbol `HMI` (read from `.dynsym` / `.dynstr` through the section headers; a library without them is refused), and its `DT_NEEDED` set must be a subset of `{libc.so, libm.so, libdl.so, liblog.so, libz.so, libsync.so, libcutils.so, libhardware.so, libnativewindow.so, libutils.so, libc++.so}`. It must not need `libvulkan.so`. Failures return `XE_STATUS_DRIVER_ELF_INVALID` naming the offending symbol or entry.
3. **Library digest.** The registry records `library_sha256` (the entry library's own SHA-256) at import, and `xe_turnip_open_vulkan` re-checks it (decision 2.2). A registry line without `library_sha256` (written by an older build) is loaded with status `unverified` and its digest is computed and stored at the next import of that package; until then opening it fails with the reason `driver <id> was imported by an older version; import it again`.
4. **`meta.json`.** When the package has one, `libraryName` must equal the entry library's basename and pass `is_safe_so_basename`; `name` and `driverVersion` are only displayed (escaped, at most 128 bytes each).
5. **User confirmation.** An Unverified import shows its SHA-256 and the text "This driver was not checked by the app's authors. It runs as native code inside the app. Only use drivers from sources you trust." and needs an explicit confirmation before it can be selected.
6. **Consequence.** Community packages whose `PT_LOAD` segments are 4 KiB aligned are refused (`NG-6`), even though they would load on this phone's 4 KiB kernel.

### 5. Sustained 30 (opt-in, default off)

1. **Setting.** `thermal.sustained30` (Boolean, default `false`) in the app's key-value store, shown on the Performance screen as a switch "Sustained 30 FPS". Turning it on shows a dialog that must be confirmed:

   > Keeps the app from lowering its frame cap below 30 FPS when the phone gets warm. The phone will run hotter. Android still slows the processor when it gets hot, and this app cannot change that, so some games will still drop below 30 FPS.

   Turning it off needs no confirmation. Thermal Mode stays independent and can be on at the same time.
2. **Data flow.** Kotlin `ThermalViewModel` → `RuntimeBridge.setFpsFloor(30 or 0)` → JNI `nativeRtSetFpsFloor` (`lifecycle_jni.cpp`) → `xe_rt_set_fps_floor(uint32_t)` → `AdpfGovernor::set_fps_floor`. `RuntimeLifecycle.start()` applies the stored value right after `setThermalMode`, so the choice survives restarts; a change applies at the next frame report (about 500 ms).
3. **Governor rule.** `xe_rt_set_fps_floor` accepts `0` (off) or a value of `FPS_LADDER` (60, 40, 30, 24, 20); anything else returns `XE_STATUS_INVALID_ARG`. In `step`, the returned `target_fps` becomes `max(tier_target, min(fps_floor, base_target_fps))`. With the floor at 30 and the base at 60: Cool 60, Warm 30 (was 24), Throttled 30 (was 20). `thermal_tier` and `hud_downsample` still report the real tier, so the HUD and the telemetry stay honest. `configure` (and `xe_adpf_init`) leave the floor unchanged. The crate stays `#![forbid(unsafe_code)]` and lock-free (one more `AtomicU32`).
4. **Host.** No change. The host already applies `target_fps` only above Cool, as `min(profile limit, target_fps)`, and votes for that rate with `ANativeWindow_setFrameRate`; with the floor the cap and the vote are 30 instead of 24 or 20. A per-title profile with `framerate_limit = 30` behaves the same with the setting on or off.
5. **`max_worker_threads` is explicitly not wired.** The field keeps its ABI slot and its values and is documented as advisory and unused. Reasons: upstream reads `vulkan_pipeline_creation_threads` once at start-up, so live changes need another upstream patch; pipeline-creation threads sleep when no pipeline is pending, so they add no heat in steady play; and cutting them under heat lengthens the pipeline waits that already reach 855.5 ms during play, which works against a steady 30. Revisit only with a device measurement that shows compile threads contributing heat in steady play.
6. **What Sustained 30 does not touch.** It creates no performance-hint session, writes no sysfs or KGSL property, calls no turbo API and does not change the thermal headroom thresholds.

### 6. Pipeline-cache persistence (patch P20)

1. **Upstream patch `p20-vulkan-save-pipeline-cache.patch`** (`third_party/patches/xenia/`; targets `src/xenia/gpu/command_processor.h`, `src/xenia/gpu/vulkan/vulkan_command_processor.h`, `src/xenia/gpu/vulkan/vulkan_pipeline_cache.h`, `src/xenia/gpu/vulkan/vulkan_pipeline_cache.cc`):
   - `CommandProcessor` gains `virtual bool SaveDriverPipelineCache() { return false; }`, documented "Writes the host driver's pipeline cache to disk. Callable from any thread."
   - `VulkanCommandProcessor` overrides it: `return pipeline_cache_ && pipeline_cache_->SaveVkPipelineCache();`.
   - `VulkanPipelineCache` gains a public `bool SaveVkPipelineCache()`, which takes a new `std::mutex vk_pipeline_cache_file_mutex_`. The same mutex is taken wherever `vk_pipeline_cache_` or `vk_pipeline_cache_path_` is replaced or destroyed (`InitializeShaderStorage`, `ShutdownShaderStorage`, `Shutdown`). It reads the data with `vkGetPipelineCacheData` (the cache is created without `VK_PIPELINE_CACHE_CREATE_EXTERNALLY_SYNCHRONIZED_BIT`, so this is valid while pipeline-creation threads use the cache; the patch must keep that flag unset). If the size equals the last size written in this session it returns `true` without writing. Otherwise it writes `<path>.tmp`, `fflush`es, `fsync`s, closes, and `std::filesystem::rename`s over `<path>`, deleting the temporary file on any failure and returning `false`.
   - `ShutdownShaderStorage` calls `SaveVkPipelineCache()` instead of its inline write.
   - **The file name carries the driver identity:** `<TITLEID>.<driverID as 2 hex digits>-<driverVersion as 8 hex digits>.vk.bin` (from `VulkanDevice::properties()`), so the stock driver's and Turnip's caches do not overwrite each other. Two Turnip builds with the same version share a file; Mesa rejects a blob whose header UUID does not match and upstream already falls back to an empty cache, so the cost is one recompile.
   - The `third_party/patches/xenia/README.md` table gains row P20 and the new resulting tree hash.
2. **Host ABI** (`xenia_host.h`): `int32_t xe_host_save_pipeline_cache(uint32_t timeout_ms)`. It needs a live graphics system, read under the host's existing `sweep_mutex` (which fences in-process relaunch), not the presenter wiring, so it also works in `STOPPING` after a title ended by itself. `timeout_ms == 0` queues the save on a host cache worker thread (started on first use, never on the UI thread) and returns. `timeout_ms > 0` runs the save on that worker and waits at most that long. Returns `XE_STATUS_OK` (written, unchanged, or queued), `XE_STATUS_NOT_INITIALIZED` (no graphics system), `XE_STATUS_IO_ERROR` (the write failed, or the wait timed out). It never holds `h.mutex` while writing, and never changes `xe_host_last_error`.
3. **Policy in Rust** (`xenia-android-runtime`, a pure `cache_save` module with unit tests):
   - **Stop:** `xe_rt_stop_title` calls `xe_host_save_pipeline_cache(1500)` before `xe_host_stop()`, so the cache is on disk before the app kills the process. A failure is logged and does not block the stop.
   - **Pause:** `xe_rt_set_paused(1)`, once the host accepted the request, calls `xe_host_save_pipeline_cache(0)`. Android pauses the title when the app leaves the foreground, and may kill a background process without warning.
   - **Periodic:** from `xe_rt_on_frame_presented`: the first save 90 s after the title's first frame report (warm-up), then every 300 s while frames keep arriving, always with `timeout_ms = 0`. P20's unchanged-size check makes an idle save free.
4. **What it does not do.** It does not touch the `.xsh` / `.xpso` storage (already flushed by upstream) and does not connect the `pipeline_cache_store` crate (ADR-0009 stays unimplemented).

## Consequences

- Turnip becomes selectable and, if the device accepts the hooked loader, loads. Whether it renders this title correctly (GMEM glitches, `TU_DEBUG=sysmem`), whether it lowers the graphics thread's kernel time, and whether it is faster or cooler than the stock driver are all **unverified on device**.
- Changing the driver always costs an app restart. A crash while starting a driver costs one more restart, after which the device driver is used and the Driver Manager says why.
- Three more `.so` files (a few hundred KiB) ship in the APK. `useLegacyPackaging = true` can no longer be changed without breaking Turnip.
- The repository now carries C++ that walks the linker's code to reach private linker entry points. It runs only when a custom driver is selected, never creates an RWX mapping after the patches, and can be turned off with `debug.xf7.custom_driver=0`. A future Android release can still break it; the probe then reports the failure and the device driver stays. Once it has run, BTI stays off on two linker pages for the rest of the process (Amendment 1, point 1).
- Sustained 30 makes the app run hotter when it is on. On the recorded phone, the system then caps clocks harder, so the achieved rate can stay below 30 in some scenes, and a long session can end at thermal status 3 or higher as in [`m4-verification.md`](../m4-verification.md) 8.5. That is the owner's opt-in trade.
- The first launch of a title after this change still compiles every pipeline; later launches load the driver cache. Changing drivers starts a separate cache per driver version.
- Single-library and 16 KiB-aligned rules refuse some community driver packages.

## Alternatives considered

- **Keep the in-house sealed-`memfd` + `sphal` loader and fix its namespace.** It loads the HAL module at best; it still is not a loader and has no swapchain. Making it one means re-implementing libadrenotools' loader hook. Rejected.
- **Call Turnip's `HMI` → `hwvulkan_device_t::GetInstanceProcAddr` directly.** Still needs `libcutils.so` and friends from the `sphal` namespace, and the HAL has no Android swapchain of its own. Rejected.
- **Pin the hrydgard forks as submodules instead of vendoring patched sources.** Network fetch at build time and a dependency on a personal fork; rejected. Vendored sources keep the build offline and the release reproducible (`GATE-C10`).
- **Link libadrenotools statically into `libxenia_android_core.so`.** Puts the linker walk in every start's address space and would need Rust or C++ link changes; rejected in favour of a run-time `dlopen` of a separate library.
- **`adrenotools_set_turbo(true)` / KGSL power properties.** Changes the device's GPU power control, which the honest scope excludes, and adds GPU heat on a CPU-bound workload. [`perf-60fps.md`](../perf-60fps.md) row G-9 already rejected an app-held KGSL power constraint. Rejected.
- **Sustained 30 as a hard 30 FPS lock (ceiling as well as floor).** Would change the presentation of titles that run at 60 when cool, and per-title profiles already provide a 30 FPS cap where wanted. Rejected.
- **Wire `max_worker_threads` to `vulkan_pipeline_creation_threads`.** Rejected (decision 5.5).
- **Save the pipeline cache only on stop.** Loses it when Android kills a backgrounded app; rejected in favour of stop + pause + periodic.

## Work split (distinct file ownership)

Each file has exactly one owner. Interfaces between owners are the contract file, the JNI symbol list below and the CMake target names.

### (a) devops-engineer: vendoring, build, packaging, audit, docs that state gates

Files:
- `third_party/libadrenotools/**` (new: the vendored file list of decision 1.1, `CMakeLists.txt`, `README.md`, `patches/0001-*.patch`, `patches/0002-*.patch`).
- `emulator-core/src/main/cpp/CMakeLists.txt` (the `XENIA_ADRENOTOOLS_DIR` cache path and `add_subdirectory` after `include(cmake/android-ndk.cmake)`; nothing links the new targets).
- `app/build.gradle.kts` (a comment on `useLegacyPackaging = true` naming this ADR; no behaviour change expected).
- `scripts/ci/apk_audit.py` and `scripts/apk_audit.py` (new check `ADT`: `lib/arm64-v8a/libadrenotools.so`, `libhook_impl.so` and `libmain_hook.so` present and deflated; `libmain_hook.so` needs `libhook_impl.so`; none of the three needs `libvulkan*`; and, for every `.so`, no `PT_LOAD` with both `PF_W` and `PF_X`).
- `scripts/ci/ci-local.sh` (runs the re-vendor `diff` check and a grep that fails on `PROT_WRITE` combined with `PROT_EXEC` under `third_party/libadrenotools/`).
- `THIRD_PARTY_NOTICES.md`, `third_party/README.md` (libadrenotools row: vendored, pins, patches), `AGENTS.md` (section 1 `NG-5` bullet: libadrenotools is vendored and loaded only for a selected custom driver; section 1 `EC-3` bullet unchanged), `README.md` (Turnip section and the "Verified and unverified" list: Turnip loadable, unverified on device), `docs/architecture/adr/README.md` (index row for ADR-0013, ADR-0004 and ADR-0011 rows mention Amendment 1).

Verification: `./gradlew :app:assembleDebug` (stub host) and the core-linked build `./gradlew :app:assembleDebug -PxeniaUpstreamDir=<P1-P20 tree> -PxeniaUpstreamBuildDir=<dir>`; `CHECKS=C4,C5,C6,APK,ADT python scripts/ci/apk_audit.py <apk>`; `llvm-readelf -d -l` on the three libraries (record `NEEDED` and `PT_LOAD` alignment); `unzip -lv <apk>` shows them deflated; the re-vendor `diff` is empty; `./scripts/ci/ci-local.sh`.

### (b) backend-engineer: C ABI, host, Rust runtime / loader / governor, patch P20

Files:
- `emulator-core/src/main/cpp/include/xenia_android_ffi.h`, `emulator-core/src/main/cpp/include/xenia_host.h` (exactly the declarations in the contract file).
- `emulator-core/src/main/cpp/host/host.cc` (cache worker and `xe_host_save_pipeline_cache`), `emulator-core/src/main/cpp/host/host_vulkan_probe.cc` (new, `xe_host_probe_vulkan`), `emulator-core/src/main/cpp/host/host_stub.cc` (both return `XE_STATUS_CORE_NOT_LINKED`). `cmake/xenia-upstream.cmake` already globs `host/*.cc`; touch it only if the stub exclusion needs the new file named.
- `emulator-core/src/main/cpp/bridges/lifecycle_jni.cpp` (`nativeRtSetFpsFloor`), `emulator-core/src/main/cpp/bridges/driver_jni.cpp` (`nativeVulkanProbeDriver`); both stay under 200 lines.
- `emulator-core/src/main/rust/crates/turnip_loader/src/lib.rs`, `.../turnip_loader/src/zip_safe.rs`, `.../turnip_loader/src/adrenotools.rs` (new).
- `emulator-core/src/main/rust/crates/xenia-android-runtime/src/lib.rs`, `.../src/host.rs`, `.../src/cache_save.rs` (new).
- `emulator-core/src/main/rust/crates/adpf_governor/src/lib.rs`.
- `third_party/patches/xenia/p20-vulkan-save-pipeline-cache.patch` (new) and `third_party/patches/xenia/README.md` (row P20, new tree hash).

Verification: in `emulator-core/src/main/rust`: `cargo test --workspace --locked`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo fmt --check`, `cargo miri test -p adpf_governor` (new: the floor is another atomic in a lock-free type) plus the existing Miri set of `AGENTS.md` section 5; the patch queue check of `third_party/patches/xenia/README.md` on a clean checkout of the base commit gives the recorded tree hash; the core-linked build above compiles P20 and `host_vulkan_probe.cc`; `wc -l emulator-core/src/main/cpp/bridges/*` all below 200; the `// SAFETY:` grep of `GATE-C8`. Required unit tests: governor floor table (floor 0 / 30, base 30 / 60, every tier) and invalid floors; `cache_save` schedule (90 s, then 300 s, nothing before the first frame, stop and pause triggers); `zip_safe` rejects a second ELF, a missing `HMI`, an unlisted or `libvulkan.so` `DT_NEEDED`, a `meta.json` whose `libraryName` differs; the registry round-trips `library_sha256` and rolls back to no active driver; `xe_turnip_open_vulkan` returns `ALREADY_INITIALIZED` after a handle was handed out, honours the kill switch, and refuses an empty `native_lib_dir` on Android; the probe JSON for "custom requested, driverID 8" yields `DRIVER_LOAD_FAILED` and drops the custom handle (tested through the pure decision function, not a device).

### (c) frontend-engineer: Kotlin settings, Driver Manager, start-up sequence, JNI-facing Kotlin

Files:
- `emulator-core/src/main/kotlin/com/xenia/fold7/nativebridge/NativeRuntime.kt` (`external fun nativeRtSetFpsFloor(fps: Int): Int`, `external fun nativeVulkanProbeDriver(): String`, and wrappers).
- `app/src/main/kotlin/com/xenia/fold7/nativebridge/NativeRuntimeApi.kt`, `NativeBridges.kt`, `RealNativeBridges.kt`, `RuntimeLifecycle.kt`, `fake/RecordingNativeRuntimeApi.kt`, `fake/FakeNativeBridges.kt`.
- `app/src/main/kotlin/com/xenia/fold7/AppContainer.kt` (pass `applicationInfo.nativeLibraryDir` to `RuntimeLifecycle`).
- `app/src/main/kotlin/com/xenia/fold7/thermal/ThermalViewModel.kt`, `thermal/PerformanceScreen.kt`.
- `app/src/main/kotlin/com/xenia/fold7/drivers/DriverManagerViewModel.kt`, `drivers/DriverManagerScreen.kt`, `drivers/DriverVerifier.kt` (mirror the single-library rule for the pre-import preview only; Rust stays authoritative).
- Tests: `app/src/test/kotlin/com/xenia/fold7/thermal/ThermalViewModelTest.kt`, `drivers/DriverManagerViewModelTest.kt`, `nativebridge/RuntimeLifecycleTest.kt`, `nativebridge/RealNativeBridgesTest.kt`.

Verification: `./gradlew :app:testDebugUnitTest`, `./gradlew :app:lintDebug`, `./gradlew :app:assembleDebug`. Required unit tests (with the recording fake): the start-up sequence of decision 3.3 in all four outcomes, including the crash guard (pending equals active at start, so no open happens); Sustained 30 needs the dialog confirmation, persists, and is re-applied at start; selecting a driver triggers the restart prompt and never calls `openVulkanDriver` mid-process.

### Interfaces and ordering

| From → to | Interface |
|---|---|
| devops → backend | The three library file names in `nativeLibraryDir`, and the exported symbol `adrenotools_open_libvulkan` with the upstream signature. Backend does not need the libraries to compile or unit-test. |
| backend → frontend | JNI symbols `Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeRtSetFpsFloor(JNIEnv*, jclass, jint) -> jint` and `Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeVulkanProbeDriver(JNIEnv*, jclass) -> jstring` (JSON of the contract, or `{"error_code":N}`), plus the existing `nativeOpenVulkanDriver`. Status codes are `XeStatus`. |
| backend ↔ upstream | P20's `CommandProcessor::SaveDriverPipelineCache()`. |

Order: this ADR and contract first (done). Then (a), (b) and (c) in parallel; (c) codes against the fakes. Integration needs all three merged, then the core-linked build, `apk_audit`, and the device checks below. Nobody commits to `main`.

## Verification

Build host (all three owners, before handoff): the checks listed per owner and `./scripts/ci/ci-local.sh`.

Device checks (owner; each result is **unverified on device** until recorded in `m4-verification.md`):

1. Cold start with the device driver on the recorded phone (Android 17): no crash; `adb logcat | grep -i linkernsbypass` shows nothing (the bypass is not touched without a custom driver).
2. Select the bundled Turnip, restart: the Driver Manager shows the probe (`driverID 18`, `turnip Mesa driver`, `Mesa 26.0.0-devel (git-9a720fe0e4)`); logcat tag `hook_impl` shows `loading custom driver`; no `avc: denied` line for the app (the custom driver is mapped from an `app_data_file`).
3. Launch title 4156084E on Turnip: picture inspected for corruption; then with `TU_DEBUG=sysmem`.
4. The section 8.2 opening scene, Turnip against the stock driver: graphics command thread kernel time and FPS, from a cool phone, on USB power, as the record's method.
5. Rename the driver library on the phone (`run-as`): restart shows the named digest or load failure and the device driver.
6. `adb shell setprop debug.xf7.custom_driver 0`: restart uses the device driver with the kill-switch reason.
7. Pipeline cache: play 2 minutes, press Stop: `4156084E.<id>-<version>.vk.bin` exists in the shader-storage local root under the host's `cache_root` (check with `run-as`); the next launch logs `Loaded <N> bytes of VkPipelineCache data`; compare the process CPU time of the first 60 s of both launches.
8. Sustained 30 on, the section 8.2 run: HUD target 30 in Warm; `dumpsys SurfaceFlinger` shows `requestedFrameRate` 30; record FPS per 20 s window and skin temperature at the end.

## Risks and open questions

| ID | Risk | Mitigation |
|---|---|---|
| R13-1 | **Android 16/17 linker changes break the bypass** (the phone is recorded at API 37, where PPSSPP turned custom drivers off). The patched code is reported working on Android 15 with an Adreno 830 (GameNative#2520) and was not tested on 17 by anyone cited. | Patches 0001/0002 remove the start-up crash path; the bypass runs only for a selected driver; failure is reported by the probe; crash guard; kill switch. Device check 1 and 2. |
| R13-2 | **The bundled Turnip does not drive this Adreno 830.** It is a draft build (`26.0.0-devel`, `9a720fe0e4`) whose relation to the ADR-0004 minimum commit `901c006e` is unchecked; `FD830` / `FD830v2` strings exist but the phone's chip ID was not compared. | The probe reports zero devices or the wrong driver by name; the device driver stays. Owner action: confirm the chip ID from the stock driver's `deviceID` (probe) against Mesa's `freedreno_devices.py` at `9a720fe0e4`, and reconcile ADR-0004's Mesa claim with the binary. |
| R13-3 | **SELinux refuses to map an `app_data_file` as executable.** `docs/LESSONS-LEARNED-v0.1.md` asserts this for `targetSdk = 36`; AOSP's stated restriction for apps targeting API 29+ is on `exec()` of files in the app's home directory, and libadrenotools users load drivers from `filesDir`. Not verified on this phone. | The load fails with the linker's message and an `avc` line; device check 2 records it. If it is denied, the fallback is a design change (not in this ADR). |
| R13-4 | **Upstream libadrenotools is unmaintained** (no commit since 2024-09-10; the fix PRs are open). | Vendored, patched copy; re-pin when merged. |
| R13-5 | **`-z global` data-symbol collision** (`android_get_exported_namespace`, reported on Android 11 when `hook_impl` was linked with `-z global`). | `hook_impl` is linked without `-z global` and with `--exclude-libs,ALL`; minimum SDK is 35. |
| R13-6 | **Sustained 30 raises temperature** and can end at a higher thermal status. | Opt-in, default off, warning dialog; the OS still enforces its limits. |
| R13-7 | **A pipeline-cache write on a stalled GPU or storage path delays the stop.** | Bounded wait (1.5 s) on stop; background saves never block the UI thread; atomic rename keeps the old file on failure. |
| R13-8 | **Hidden silent fallback inside the hook** (`hook_impl` falls back to the stock driver). | The probe's `driverID` check (decision 2.5). |

## Amendment 1 (2026-12-25): review outcomes, trust boundary and known limits

Contract: [`turnip-adrenotools-and-sustained-30.md`](../contracts/ffi/turnip-adrenotools-and-sustained-30.md) section 6. Nothing here is verified on a device.

### Context

A review of the implementation found that the earlier text overstated what the package checks and the probe prove, and left some limits of the linker bypass, the crash guard and the cache save unstated. This amendment records the outcomes as decisions and known limits. Where it conflicts with decisions 1 to 6 above, it wins.

### Decision

1. **The linker namespace bypass weakens process hardening for the rest of the process.** After patch 0001, liblinkernsbypass calls `mprotect(..., PROT_READ | PROT_EXEC)` on the page holding `libdl.so`'s `dlopen` and on the page holding the linker's `__loader_dlopen` (`lib/linkernsbypass/android_linker_ns.cpp`). That removes BTI from both pages until the process ends. The driver namespace that `hook_impl` creates is `ANDROID_NAMESPACE_TYPE_SHARED` and parented to the `sphal` namespace the loader passes in (`src/hook/hook_impl.cpp`), so driver code can reach private platform libraries that an app namespace cannot. There is no privilege change: same UID, same SELinux context. Mitigations: the bypass runs only when a custom driver is selected, plus the kill switch (decision 2.7) and the crash guard (decision 3.3). Vendored patch **0003** (`patches/0003-linkernsbypass-seal-memfd-and-check-errors.patch`) hardens it:
   - Both `mprotect` calls fail closed. If either fails, symbol resolution stops and `linkernsbypass_load_status()` stays false, so `libhook_impl.so` refuses the load (patch 0002) and the probe reports the failure.
   - The `memfd` for the SONAME-patched `libvulkan.so` is created with `MFD_CLOEXEC | MFD_ALLOW_SEALING`. The writable shared mapping used for patching is `munmap`ped. The `memfd` is sealed `F_SEAL_WRITE | F_SEAL_SHRINK | F_SEAL_GROW | F_SEAL_SEAL` before `android_dlopen_ext`, and a seal failure fails the load. The fd is closed once the load returns.
   - The SONAME patcher bounds-checks the ELF headers it walks.

   Patch 0003 is not sent upstream.
2. **The ELF checks are not the trust boundary.** The `HMI` export, the `DT_NEEDED` allowlist (decision 4.2), and the checks this amendment adds are compatibility and sanity checks. The added checks: the dynamic section is found through `PT_DYNAMIC` in the program headers and must agree with the section headers; no `PT_LOAD` has both `PF_W` and `PF_X`; no `DT_TEXTREL` and no `DF_TEXTREL` in `DT_FLAGS`. The allowlist drops `libutils.so` and `libc++.so` (amends decision 4.2), leaving nine entries: `libc.so`, `libm.so`, `libdl.so`, `liblog.so`, `libz.so`, `libsync.so`, `libcutils.so`, `libhardware.so`, `libnativewindow.so`. A static constructor in the driver runs at load and can load or do anything the app can. **The trust boundary is the user's consent** in the unverified-driver dialog (decision 4.5), which now adds: "It can read and change your game library and save data." **"Verified" means the package's SHA-256 matches the APK's own manifest pin** (`app/src/main/assets/drivers/driver-manifest.json`), and nothing else. A SHA-256 that the user types at import is an integrity check only: a match still yields **Unverified**, a difference yields Mismatch (blocked). Native enforces this through `xe_driver_import_zip_fd_pinned`: only the bundled package is imported with `pinned = 1` and its manifest SHA-256.
3. **The probe's `driverID == 18` is a functional signal, not an integrity check.** The value is reported by the code that was loaded; a driver can report any `driverID`. It tells the app which driver answered, so that the hook's silent fallback is caught (decision 2.5). It proves nothing about what the code is.
4. **The crash guard covers the open and the probe only.** `driver.pendingId` is cleared after the probe succeeds (decision 3.3.3). A native crash later, in `vkCreateDevice` at title launch or at the first draw, is not caught: the driver stays active and the next start loads it again. This is a known gap, and it stays open: a second marker (set before the first title launch with a custom driver, cleared after the first presented frame) was not built, because the Kotlin side has no frame-presented signal to clear it on.
5. **A hung `vkCreateInstance` blocks start-up.** `xe_rt_probe_vulkan_driver` holds the runtime's `OPEN_CUSTOM` lock across `xe_host_probe_vulkan`, which calls `vkCreateInstance`. If the driver never returns, `RuntimeLifecycle.start()` never returns and there is no timeout. Recovery is a force-stop; the crash guard then deactivates the driver at the next start, because `driver.pendingId` is still set.
6. **`meta.json` rules (replaces decision 4.4).** When a package has a `meta.json`, `libraryName` is **required** (stricter than decision 4.4, which checked it only when present), must equal the entry library's basename and must pass `is_safe_so_basename`. `meta.json` is parsed strictly (`turnip_loader/src/meta_json.rs`, RFC 8259): it must be valid UTF-8, at most 64 KiB, exactly one JSON object nested at most 16 deep, with no repeated top-level key. `name` and `driverVersion` are display-only: Unicode format characters (category `Cf`, which includes bidirectional overrides) and control characters are stripped, then the 128-byte limit applies.
7. **User driver IDs and first import (amends decisions 3.1 and 4).** A user import's `driver_id` carries at least 128 bits of the package SHA-256 (`user-turnip-<at least 32 hex digits>`). A user import whose `driver_id` already exists with a different `sha256_hex` is refused with `XE_STATUS_INVALID_ARG` and the reason `driver <id> is already installed from a different package; delete it first`. A pinned import (an app update of the bundled package) may replace its own `driver_id`. An import never makes itself active, not even the first one: the device's own driver stays the default until the user selects a driver.
8. **A failed custom-driver probe offers a restart.** The probe drops the custom handle (decision 2.5), but the rejected driver library and the hook stay mapped. After a failed probe with the driver mapped, start-up records the failure (decision 3.3.4), reports `DriverStartup.Failed.driverMapped`, and the Driver Manager opens its "Restart now" prompt (`RestartReason.RejectedDriverMapped`). The restart is user-confirmed. Until the user restarts, the rejected library stays mapped, but no title uses it: the active driver is already the device driver.
9. **Cache save gating (amends decision 6.2 and 6.3).** The save is gated by `graphics_life_mutex` and `graphics_alive` in `host.cc`, separate from `sweep_mutex` and the presenter wiring. The cache worker holds `graphics_life_mutex` for a whole save. Every path that destroys the graphics system first calls `RetireGraphics`, which takes that mutex, so destruction waits for at most one save in flight. Stop waits at most 1.5 s for a save (`cache_save::STOP_TIMEOUT_MS`). A title that ended by itself keeps its graphics system, so a save then still works. P20 skips the write only when both the size and the XXH3-64 of the cache data match the last write in the session. After the rename it makes a best-effort `fsync` of the parent directory. The patch queue gives tree `b9efe77ae942750f52f9cf39bb21379a738694e4` (`third_party/patches/xenia/README.md`).
10. **Licence notices in the APK.** A Gradle task in `app/build.gradle.kts` copies the root `THIRD_PARTY_NOTICES.md` into generated assets as `licenses/THIRD_PARTY_NOTICES.md`. The `LIC` check of `apk_audit.py` fails an APK where that asset is missing or empty; `ci-local.sh` runs it. The app shows the notices in an "Open-source licences" dialog under Performance → About. This completes decision 1.6, which put them only in the repository.
11. **Supply chain of the bundled Turnip.** The bundled package is a third-party prebuilt: `K11MCH1/AdrenoToolsDrivers` release `v26.0.0-rc08`, `Mesa 26.0.0-devel (git-9a720fe0e4)`, built from a merge-request branch, not from Mesa `main`. It is not reproducible from source here. For this package, "Verified" (point 2) means "pinned by the app": the bytes are the bytes the app's authors chose. It says nothing about who built them or from what. Follow-up: build Turnip in CI from a pinned Mesa commit and pin that output instead.
12. **Exported symbols of the hook libraries.** `libadrenotools.so` exports only `adrenotools_open_libvulkan` (`third_party/libadrenotools/adrenotools.map`). `libhook_impl.so` exports only the following (`hook_impl.map`):
    - `init_hook_param` and `init_gsl`, which are `dlsym`ed;
    - `hook_android_dlopen_ext` and `hook_android_load_sphal_library`, which `libmain_hook.so` binds.

    `hook_fopen`, `hook_gsl_memory_alloc_pure_64` and `hook_gsl_memory_free_pure` stay hidden, because only the file-redirect and GPU-allocation hook libraries use them and neither is built. Re-export them if `ADRENOTOOLS_DRIVER_FILE_REDIRECT` or `ADRENOTOOLS_DRIVER_GPU_MAPPING_IMPORT` is ever enabled. `libmain_hook.so` has no version script; it is linked `-z global` as upstream.
13. **Probe guards.** While `xe_host_probe_vulkan` runs, the host's `probing` flag makes `xe_host_launch` refuse with `XE_STATUS_ALREADY_INITIALIZED`. Before probing, the runtime re-`stat`s the opened driver library (device, inode, size, modification time). If any differs from the values taken at its digest check, it drops the custom driver with the reason `driver <id> did not load: its library changed on disk after it was checked`.
14. **Start-up and selection in Kotlin** (decision 3):
    - `TitleLauncher.launch` returns `DriverNotReady` until `RuntimeLifecycle.driverStartup` is set.
    - An open or probe that answers `XE_STATUS_ALREADY_INITIALIZED` keeps the selection and reports it as not checked in this session.
    - Deleting the active driver, or a failed start, falls back to the device driver.
    - `driver.activeId` is committed off the main thread and its result is checked. "Restart now" waits until the write has landed, and a failed write is reported.
    - The UI shows Verified only for a native result that matches the manifest.

### Known limits (summary)

| ID | Limit | Mitigation or follow-up |
|---|---|---|
| R13-9 | BTI is off on two `libdl` / linker pages, and the driver namespace reaches private platform libraries, for the rest of a process that loaded a custom driver (point 1). | Custom driver only, kill switch, crash guard; patch 0003 fails closed. |
| R13-10 | An imported driver is arbitrary native code; the ELF checks cannot stop it (point 2). | The user's explicit consent; "Verified" only for the APK's own pin. |
| R13-11 | A crash after the probe (`vkCreateDevice`, first draw) is not guarded (point 4). | Open. A second marker needs a frame-presented signal in Kotlin first. Until then: the kill switch, or select the device driver. |
| R13-12 | A hung `vkCreateInstance` blocks `start()` with no timeout (point 5). | Force-stop; the crash guard deactivates the driver at the next start. |
| R13-13 | The bundled Turnip is a non-reproducible third-party prebuilt (point 11). | Follow-up: build from a pinned Mesa commit in CI. |

### Implementation status

Re-checked against the working tree on 2026-12-25 after the backend, devops and frontend fix rounds (uncommitted on `fable/m5-perf-60fps`). Points 1 to 3 and 5 to 14 describe code that is in the tree. Point 4's second marker is **not built** and stays a known gap (R13-11). Being in the tree means implemented, not verified on device.

### Verification

- Host: the `turnip_loader` unit tests for these rules:
  - `meta.json` with duplicate keys, bad text or no `libraryName`;
  - `Cf` and control-character stripping;
  - `PF_W | PF_X`, `DT_TEXTREL` and the dropped `libutils.so` / `libc++.so`;
  - the 128-bit ID, the same-ID-different-package refusal, and pinned versus user import status.

  Also the runtime test that a library changed after its check is dropped before probing; `revendor.sh --check` with patch 0003; `CHECKS=...,ADT,LIC` of `apk_audit.py` and its self-test (`scripts/ci/audit-selftest.sh`).
- On device (each **unverified on device** until recorded in [`m4-verification.md`](../m4-verification.md)):
  - device checks 1, 2 and 6 again with patch 0003;
  - a driver that reports a non-Turnip `driverID` leads to the restart prompt, and after it the device driver;
  - a title that ends by itself, then a pipeline-cache save before the process ends (the `.vk.bin` of device check 7 is written);
  - the licences dialog opens from the APK asset.
