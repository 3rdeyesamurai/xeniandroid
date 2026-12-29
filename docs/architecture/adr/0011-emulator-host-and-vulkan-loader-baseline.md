# ADR-0011: Emulator Host Layer & Vulkan Loader Baseline

- **Status:** Accepted (M4)
- **Date:** 2026-12-21
- **Inputs:** ADR-0001 (upstream base), ADR-0002 (FFI boundary), ADR-0004 (Turnip loader), ADR-0008 (SAF VFS), `third_party/patches/xenia/README.md`

## Context

1. `libxenia_android_core.so` contains the patched Xenia core. Upstream's desktop application (`src/xenia/app`) is not built on Android, and upstream's Android windowing classes are bound to its own Java activity (`jp.xenia.emulator.WindowedAppActivity`). Something in this repository has to create the emulator, give it a window, an audio system and an input driver, and start a title.
2. `Emulator` dereferences its display window, calls `CallInUIThreadSynchronous` and, at about twenty kernel UI call sites (message boxes, the storage device selector, sign-in, toasts), dereferences its ImGui drawer without a null check. A `ui::Window`, a running UI loop and an `ImGuiDrawer` are therefore mandatory.
3. Upstream has no in-process teardown: title exit paths end in `std::quick_exit` unless the embedder installs handlers, and `xe::FatalError` aborts. It has no pause call either. The fork runs guest threads as fibers under a cooperative scheduler (`src/xenia/kernel/guest_scheduler.*`) that can suspend a thread at a safepoint.
4. The bundled Turnip package ships a Mesa Vulkan HAL module (`vulkan.ad08xx.so`, SONAME `libvulkan_freedreno.so`). Its only exported dynamic symbol is `HMI`. A HAL module is loaded by the Android Vulkan loader; it does not replace it, and it does not implement `VK_KHR_surface`, `VK_KHR_android_surface` or `VK_KHR_swapchain`, which the presenter needs. Using it requires a hooked system loader such as libadrenotools, which is not vendored in this repository.
5. FFmpeg's AArch64 NEON assembly references preemptible symbols with non-PIC relocations, so it only links into a shared object when archive symbols are not exported.
6. Xbox 360 titles present at 30 or 60 frames per second against a 60 Hz video output; the Fold 7 panel runs up to 120 Hz, and a Vulkan swapchain cannot choose the display mode.

## Decision

1. **Build.** `:emulator-core:xeniaUpstreamBuild` configures and builds the patched upstream tree named by `-PxeniaUpstreamDir` (or `XENIA_UPSTREAM_DIR`) into static libraries, with the same NDK, ABI, platform level and 16 KiB page settings as the wrapper build and with `XENIA_ENABLE_LTO=OFF`. `-PxeniaUpstreamBuildDir` reuses an existing build tree. `cmake/xenia-upstream.cmake` compiles `host/*.cc` against upstream headers and links the upstream archives, the Rust runtime and the host in one `--start-group`, with `-Wl,--exclude-libs,ALL`. Without `xeniaUpstreamDir` the library builds with `host/host_stub.cc` and every host call returns `XE_STATUS_CORE_NOT_LINKED`.
2. **Host layer.** `emulator-core/src/main/cpp/host/` implements `include/xenia_host.h`: a native UI thread that pumps a `WindowedAppContext`, a `Window` over the app's `ANativeWindow`, an `ImGuiDrawer` wired to the title's presenter, an emulator thread that runs `Setup`, `SetupSubsystems` and the launch, an `AudioSystem` that feeds the Rust audio pipeline, an `InputDriver` that reads the Rust input mapper, a pause worker and a watcher for the title's main thread. The host registers the listeners upstream's own front end registers (`on_launch`, `on_title_closing`, `on_before_shutdown`, `on_relaunch_failed`, `on_exit`), so a title that launches another title keeps a presenter. The host makes no JNI calls and installs no signal handlers; upstream owns SIGSEGV, SIGBUS, SIGILL and SIGTRAP.
3. **Facade.** The Rust runtime stays the single entry point for the app (`xe_rt_*`). It resolves the title, owns the last error and the pacing policy, and calls the host through `xe_host_*`. The host calls back for audio, input, frame pacing, the Vulkan loader handle and the guest memory file.
4. **Vulkan loader baseline.** `xe_vulkan_get_injected_handle()` returns the Android system loader, opened at run time with `dlopen("libvulkan.so")`. `libvulkan.so` is never a `DT_NEEDED` entry (`GATE-C6`). A driver library that cannot be loaded, or that does not export `vkGetInstanceProcAddr`, is refused with `XE_STATUS_DRIVER_LOAD_FAILED` and a reason that names the cause (for a failed load, the linker's own message); the system loader stays active and the Driver Manager shows the reason. This is the exception to ADR-0004 decision 4: the system loader is the stated baseline, never a silent substitute.
5. **One title per process.** `xe_host_stop()` quiesces the title and returns `XE_STATUS_RESTART_REQUIRED`; the app restarts its process. A launch that fails before the guest starts can be retried in the same process. A title that ends by itself leaves the host in `STOPPING` with a reason.
6. **Pause.** `xe_host_set_paused()` records the request and returns. A host worker mutes audio, suspends every fiber-backed guest thread through the guest scheduler, and reports `PAUSED` only after each one has parked at a safepoint; resuming releases exactly those threads. Guest time is the raw host clock (`clock_no_scaling`), so a resumed title sees the elapsed time.
7. **Configuration.** The app passes the base profile as TOML text; the host checks that it parses and writes it to `<filesDir>/xenia/xenia-edge.config.toml` before the first `config::SetupConfig`. Per-title presets live in `<filesDir>/xenia/config/<TITLEID>.config.toml` and are loaded by upstream's own `config::LoadGameConfigForFile`. There is no TOML parser in Rust or Kotlin.
8. **Title access.** A SAF document is handed to the core as `/proc/self/fd/<fd>`; the Rust runtime duplicates the descriptor at launch and holds the duplicate until the next launch or shutdown. A document provider hands the app an open descriptor, and Android refuses to open `/proc/self/fd/<fd>` a second time by path, so the patched core duplicates the descriptor wherever it opens such a path (`xe::filesystem::OpenFile` and `MappedMemory::Open`, patch P15). A title in the app's own external files directory is handed over as its real path. A loose executable or a content package reads sibling files, so the app offers those only from its own directory.
9. **Pacing.** The thermal governor's target reaches upstream's `framerate_limit` only while the thermal tier is above Cool; otherwise the profile's own limit stands. The host votes for the display rate the title presents at (`ANativeWindow_setFrameRate`: 60, or the active limit), so the panel can settle on an exact multiple. Every governor rate divides 120.

## Consequences

- The app runs titles on the device's stock Vulkan driver. The bundled Turnip driver cannot be selected until a hooked loader is vendored; the Driver Manager reports that plainly.
- Stopping a title costs a process restart.
- Guest dialogs are answered with a gamepad; the host forwards no touch input to the drawer.
- A guest thread that never reaches a safepoint keeps a pause request pending, and the host keeps reporting `RUNNING`.
- A SAF title is read only through the one descriptor its provider handed over. The duplicates share one file position, so only one sequential stream can read such a title at a time; a memory-mapped disc image does not depend on the position. Titles in the app's own external files directory are opened by path.
- Archive symbols are hidden, so nothing in FFmpeg, zlib, zstd or mbedTLS can clash with platform libraries of the same name.
- The upstream build is a separate build tree: wrapper compile flags never leak into upstream, and upstream is built once for both app variants.
- `libnativewindow.so` is a `DT_NEEDED` entry of the core-linked library.

## Alternatives considered

- **Reuse upstream's Android activity classes.** Needs their Java class in this app, `--whole-archive` on `xenia-ui` and a private constructor; rejected.
- **`add_subdirectory` of upstream inside the wrapper CMake.** Mixes two flag sets and re-configures 1,200 targets per app variant; rejected.
- **Vendor libadrenotools now.** Gives Turnip, but adds a third-party download and a second loader path that cannot be exercised without a device; deferred to an owner decision.
- **Second process for emulation.** Avoids restarting the UI on stop, but duplicates runtime initialisation and SAF hand-off; revisit if restart latency matters.
- **Pause by scaling guest time.** `Clock::set_guest_time_scalar` does nothing while `clock_no_scaling` is set, which the Android profile needs; rejected.
- **A null ImGui drawer.** Crashes at the first guest dialog; rejected.

## Verification

See `docs/architecture/m4-verification.md` for the commands and results recorded on the build host. Nothing in this ADR is verified on a Galaxy Z Fold 7.

## Amendment 1 (2026-12-25): hooked loader, driver probe, Sustained 30, pipeline-cache save

Full record: [ADR-0013](0013-turnip-adrenotools-sustained-30-and-pipeline-cache.md). Contract: [`turnip-adrenotools-and-sustained-30.md`](../contracts/ffi/turnip-adrenotools-and-sustained-30.md). Not implemented; nothing here is verified on a device.

### Context

- **The deferred "Vendor libadrenotools now" alternative is now an owner decision** (2026-12-25), so the hooked loader of context 4 is coming.
- **Owner goal:** steady 30 FPS. The app's own governor caps Warm at 24 FPS and Throttled at 20 FPS, and votes for those display rates (decision 9).
- **The driver pipeline cache never reaches disk.** Upstream writes it only in `ShutdownShaderStorage`, which never runs because decision 5 ends a title with a process kill. Every launch therefore recompiles every stored pipeline in the driver.

### Decision

1. **Decision 4, extended.**
   - `xe_vulkan_get_injected_handle()` returns the libadrenotools loader handle when a custom driver was opened at start-up; otherwise it returns the system loader, as before.
   - The driver is opened once per process, before any title, and refused once any Vulkan handle has been handed out.
   - A new probe (`xe_rt_probe_vulkan_driver` → `xe_host_probe_vulkan`, in `host/host_vulkan_probe.cc`) creates a throw-away instance and reads `VkPhysicalDeviceDriverProperties`.
   - A custom driver counts as loaded only when `driverID == VK_DRIVER_ID_MESA_TURNIP`. Otherwise the custom handle is dropped, the system loader stays, and the reason is named. This catches libadrenotools' own silent fallback, so the system loader remains "the stated baseline, never a silent substitute".
   - `GATE-C6` is unchanged: nothing links `libvulkan.so`, and libadrenotools opens a private copy of the system loader at run time.
2. **Decision 5, extended.**
   - Changing the Vulkan driver is one more reason for the process restart that decision 5 already requires.
   - Before `xe_host_stop()`, the runtime calls the new `xe_host_save_pipeline_cache(1500)`, which uses upstream patch P20: `CommandProcessor::SaveDriverPipelineCache()` → `VulkanPipelineCache::SaveVkPipelineCache()`. That function does an atomic write, and the file name is keyed by driver ID and version.
   - The runtime also saves without waiting on pause, 90 s after the first frame, and every 300 s after that.
   - The stop proceeds even if the save fails or times out.
3. **Decision 9, extended.**
   - An opt-in setting, *Sustained 30* (default off, confirmed through a heat warning), sets a governor floor through `xe_rt_set_fps_floor(30)`.
   - The governor then never returns a target below 30 FPS, so the host's cap and its `ANativeWindow_setFrameRate` vote stay at or above 30 in every tier. 30 divides 120.
   - The host code is unchanged. `thermal_tier` still reports the real tier.
   - `XeFramePacingTarget::max_worker_threads` stays unwired; it is advisory and unused (ADR-0013 decision 5.5).
   - Nothing changes OS thermal behaviour: no hint session, sysfs or KGSL writes, and no turbo.

### Consequences

- **Consequence 1 ("The bundled Turnip driver cannot be selected …") is superseded.** Turnip becomes selectable. Whether it works on the Adreno 830 is unverified.
- **Stopping a title can take up to 1.5 s longer** while the driver cache is written.
- **With Sustained 30 on, the phone runs hotter.** Android's own clock caps still apply, so 30 FPS is not guaranteed.

### Verification

- Build-host checks are listed in ADR-0013's work split.
- On device: ADR-0013 device checks 1 to 4, 7 and 8.
