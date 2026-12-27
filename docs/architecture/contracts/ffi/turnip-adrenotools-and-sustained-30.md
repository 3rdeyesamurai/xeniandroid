# FFI Contract: Turnip Through libadrenotools, Sustained 30 & Pipeline-Cache Save

Decision record: [ADR-0013](../../adr/0013-turnip-adrenotools-sustained-30-and-pipeline-cache.md). This file is the contract the backend and frontend owners implement against; the header changes below are written here first and then copied into `emulator-core/src/main/cpp/include/xenia_android_ffi.h` and `xenia_host.h` (contract first, `AGENTS.md` section 3). It supersedes the `xe_turnip_open_vulkan` row of [gpu-thermal-and-telemetry.md](gpu-thermal-and-telemetry.md) section 1 once implemented.

**Status: implemented; not verified on device.** Section 6 adds the review outcomes of ADR-0013 Amendment 1, including the pinned import; one known gap remains (a crash after the probe is not guarded). Thermal policy stays driver-agnostic: Turnip and the stock driver share the same `adpf_governor` and the same thread bins ([ADR-0014](../../adr/0014-turnip-thermal-governance-and-surgical-thread-bins.md)); this contract adds no Turnip-specific thermal, clock, or affinity rule.

No `XeStatus` or `XeHostState` value is added, removed or renumbered. Every new function returns an `XeStatus` and, on failure, leaves a reason in `xe_rt_last_error` (runtime functions) or `xe_host_last_error` (host functions, except `xe_host_save_pipeline_cache`, which never changes it).

---

## 1. Runtime facade (`xenia_android_ffi.h`, Rust `xenia-android-runtime`)

```c
// Sustained 30: lowest frame cap the governor may return. 0 = off.
int32_t xe_rt_set_fps_floor(uint32_t fps_floor);

// Creates a throw-away VkInstance through xe_vulkan_get_injected_handle() and reports the driver as JSON.
int32_t xe_rt_probe_vulkan_driver(uint8_t* out_json_buf, size_t buf_cap, size_t* out_len);
```

| Function | Contract |
|---|---|
| `xe_rt_set_fps_floor` | `[CONTROL-PLANE]` Any thread, any time after `xe_rt_init`. `fps_floor` is `0` or one of `FPS_LADDER` (60, 40, 30, 24, 20); anything else returns `XE_STATUS_INVALID_ARG` and changes nothing. Before `xe_rt_init`: `XE_STATUS_NOT_INITIALIZED`. Effect: from the next `xe_rt_on_frame_presented`, `XeFramePacingTarget::target_fps = max(tier_target, min(fps_floor, base_target_fps))`. `thermal_tier`, `hud_downsample` and `max_worker_threads` are not affected. The floor survives `xe_adpf_init` and title relaunches; it does not survive the process (Kotlin re-applies it at start). |
| `xe_rt_probe_vulkan_driver` | `[CONTROL-PLANE]` Lifecycle executor only, after `xe_rt_init` and, when a custom driver is selected, after `xe_turnip_open_vulkan`; never while a title is running (`XE_STATUS_ALREADY_INITIALIZED`). Calls `xe_host_probe_vulkan` (section 3). Writes the JSON below and returns `XE_STATUS_OK` when the injected loader works and, if a custom driver is open, `driver_id == 18` (`VK_DRIVER_ID_MESA_TURNIP`). If a custom driver is open and the probe fails or reports another driver: drops the custom handle (later `xe_vulkan_get_injected_handle` calls return the system loader), rolls the registry's active driver back to none, still writes the JSON (when it got that far) and returns `XE_STATUS_DRIVER_LOAD_FAILED` with a reason such as `driver <id> did not load: the Vulkan driver in use is "<driver_name>" (driverID <n>), not Turnip` or `driver <id> did not load: vkCreateInstance returned <VkResult>` or `driver <id> did not load: no Vulkan device found`. Stub host: `XE_STATUS_CORE_NOT_LINKED`. Buffer too small: `XE_STATUS_OUT_OF_MEMORY` with the size in `out_len`. On success the runtime names the session driver `<driver_name> (<driver_info>)`. |

Probe JSON (one object, UTF-8, strings escaped):

```json
{
  "driver_id": 18,
  "driver_name": "turnip Mesa driver",
  "driver_info": "Mesa 26.0.0-devel (git-9a720fe0e4)",
  "driver_version": 0,
  "api_version": 0,
  "vendor_id": 20803,
  "device_id": 0,
  "device_name": "...",
  "custom_loader": true,
  "custom_requested": "user-turnip-27e400a39cae06ac22695d74b8374498",
  "matches": true
}
```

`driver_version`, `api_version`, `vendor_id` and `device_id` are the raw `uint32_t` values of `VkPhysicalDeviceProperties` (the example numbers are placeholders, not measurements). `custom_requested` is the driver id passed to `xe_turnip_open_vulkan`, or `null`. The example is the bundled package's native id: the import passes no id hint, so it is `user-turnip-` plus the first 32 hex digits of the package SHA-256, not the manifest's `turnip-a8xx-v26.0.0-rc08`. `matches` is `custom_requested == null || driver_id == 18`. `driver_id` is reported by the loaded driver itself: it says which driver answered, not what its code is (section 6).

### 1.1 Changed: `xe_turnip_open_vulkan` (signature unchanged)

```c
int32_t xe_turnip_open_vulkan(const uint8_t* driver_id_utf8, size_t driver_id_len,
                              const uint8_t* native_lib_dir_utf8, size_t native_lib_dir_len,
                              uint8_t enable_sysmem_fallback, void** out_dlopen_handle);
```

`[CONTROL-PLANE]` Lifecycle executor, once per process, before any title launch.

1. Refused with `XE_STATUS_DRIVER_LOAD_FAILED`, reason `custom drivers are turned off by debug.xf7.custom_driver=0`, when that property reads `0`.
2. Refused with `XE_STATUS_ALREADY_INITIALIZED`, reason `a Vulkan loader is already in use in this process; restart the app to change drivers`, once `xe_vulkan_get_injected_handle` has returned a non-NULL handle. The same `driver_id` already open returns `XE_STATUS_OK` and the same handle.
3. `native_lib_dir` must be absolute and contain `libadrenotools.so`, `libmain_hook.so`, `libhook_impl.so`; otherwise `XE_STATUS_DRIVER_LOAD_FAILED`, reason `hook library <name> is missing from <dir>; the APK must be installed with extracted native libraries`.
4. The entry library's SHA-256 must equal the registry's `library_sha256`; otherwise `XE_STATUS_DRIVER_SHA_MISMATCH`, reason `driver library <name> changed on disk since it was imported`.
5. Loads through `adrenotools_open_libvulkan(RTLD_NOW | RTLD_LOCAL, ADRENOTOOLS_DRIVER_CUSTOM, NULL, "<native_lib_dir>/", "<filesDir>/drivers/<id>/", "<entry library>", NULL, NULL)`; the returned handle must export `vkGetInstanceProcAddr`. Failures: `XE_STATUS_DRIVER_LOAD_FAILED` with the reason of ADR-0013 decision 2.2.
6. On success `*out_dlopen_handle` is the adrenotools loader handle. **`XE_STATUS_OK` here does not mean Turnip is in use**: the caller must run `xe_rt_probe_vulkan_driver`.
7. On every failure the active driver rolls back to none (no driver), not to a last-known-good driver.

### 1.2 Changed: driver registry and package checks

- `xe_driver_list` objects gain `"loaded": true|false` (this process has the driver's library mapped). Existing fields are unchanged.
- `xe_driver_import_zip_fd` and `xe_driver_import_zip_fd_pinned` (section 6.1) additionally refuse, with `XE_STATUS_DRIVER_ELF_INVALID` and a reason naming the cause:
  - more than one ELF entry;
  - an entry library without a dynamic `HMI` symbol or without section headers;
  - a `PT_DYNAMIC` that disagrees with the section headers;
  - a `PT_LOAD` with both `PF_W` and `PF_X`;
  - `DT_TEXTREL`, or `DF_TEXTREL` in `DT_FLAGS`;
  - a `DT_NEEDED` outside `{libc.so, libm.so, libdl.so, liblog.so, libz.so, libsync.so, libcutils.so, libhardware.so, libnativewindow.so}`;
  - a `meta.json` that breaks the rules of section 6.2.

  They record `library_sha256` in the registry and never change the active driver.
- `xe_driver_delete`, and an import into an existing `driver_id`, return `XE_STATUS_INVALID_ARG` with the reason `driver <id> is loaded in this process; restart the app first` while `loaded` is true.

## 2. Host ABI (`xenia_host.h`, C++ host)

```c
typedef struct XeVulkanDriverInfo {
  uint32_t driver_id;       // VkDriverId, 0 when the driver reports none
  uint32_t driver_version;
  uint32_t api_version;
  uint32_t vendor_id;
  uint32_t device_id;
  uint8_t custom_loader;    // filled by the runtime, not the host
  uint8_t _pad[3];
  char driver_name[256];    // VK_MAX_DRIVER_NAME_SIZE, NUL-terminated
  char driver_info[256];    // VK_MAX_DRIVER_INFO_SIZE, NUL-terminated
  char device_name[256];    // VK_MAX_PHYSICAL_DEVICE_NAME_SIZE, NUL-terminated
} XeVulkanDriverInfo;

int32_t xe_host_probe_vulkan(XeVulkanDriverInfo* out_info);
int32_t xe_host_save_pipeline_cache(uint32_t timeout_ms);
```

Layout is fixed: 24 bytes of scalars, then three 256-byte arrays (792 bytes, alignment 4). Rust mirrors it in `src/host.rs` with `#[repr(C)]` and a size and offset test.

| Function | Contract |
|---|---|
| `xe_host_probe_vulkan` | `[CONTROL-PLANE]` Any state except `RUNNING` and `STOPPING`, and not while another probe runs (`XE_STATUS_ALREADY_INITIALIZED`). While it runs, `xe_host_launch` refuses with `XE_STATUS_ALREADY_INITIALIZED`. Gets `vkGetInstanceProcAddr` from `xe_vulkan_get_instance_proc_addr()` (NULL: `XE_STATUS_DRIVER_LOAD_FAILED`); creates an instance (API 1.1, no layers, no extensions), takes the first physical device, chains `VkPhysicalDeviceDriverProperties` into `vkGetPhysicalDeviceProperties2`, copies the fields with guaranteed NUL termination, destroys the instance on every path. `vkCreateInstance` failure or zero devices: `XE_STATUS_DRIVER_LOAD_FAILED`, `xe_host_last_error` names the `VkResult` or `no Vulkan physical device`. Lives in `host/host_vulkan_probe.cc`; never touches the presenter, the window or the emulator. Stub host: `XE_STATUS_CORE_NOT_LINKED`. |
| `xe_host_save_pipeline_cache` | `[CONTROL-PLANE]` Any thread except the UI thread. Needs a live graphics system: `graphics_alive`, read under the host's `graphics_life_mutex` (separate from `sweep_mutex`), which the worker holds for the whole save. Every path that destroys the graphics system takes that mutex first, so destruction waits for at most one save. Works in `STOPPING` after a title ended by itself. No graphics system: `XE_STATUS_NOT_INITIALIZED`. Calls `CommandProcessor::SaveDriverPipelineCache()` (patch P20) on the host cache worker thread. `timeout_ms == 0`: queue and return `XE_STATUS_OK` (a save already queued or running absorbs the request). `timeout_ms > 0`: wait at most that long; `XE_STATUS_OK` when the save returned `true`, `XE_STATUS_IO_ERROR` when it returned `false` or the wait timed out. Never holds the host state mutex while writing; never changes `xe_host_last_error`. Stub host: `XE_STATUS_CORE_NOT_LINKED`. |

## 3. Runtime policy calling the host (not new symbols)

- `xe_rt_stop_title` calls `xe_host_save_pipeline_cache(1500)` before `xe_host_stop()`; a failure is logged and the stop continues.
- `xe_rt_set_paused(1)` calls `xe_host_save_pipeline_cache(0)` after the host accepted the pause.
- `xe_rt_on_frame_presented` calls `xe_host_save_pipeline_cache(0)` 90 s after the title's first frame report, then every 300 s; never on the frame path's critical section (the call only enqueues).
- `xe_rt_probe_vulkan_driver` calls `xe_host_probe_vulkan`.

## 4. Upstream patch P20 (inside the core, not part of the C ABI)

```cpp
// src/xenia/gpu/command_processor.h, class CommandProcessor (public)
// Writes the host driver's pipeline cache to disk. Callable from any thread.
virtual bool SaveDriverPipelineCache() { return false; }

// src/xenia/gpu/vulkan/vulkan_command_processor.h, class VulkanCommandProcessor (public)
bool SaveDriverPipelineCache() override;

// src/xenia/gpu/vulkan/vulkan_pipeline_cache.h, class VulkanPipelineCache (public)
bool SaveVkPipelineCache();
```

File name: `<TITLEID 8 hex>.<driverID 2 hex>-<driverVersion 8 hex>.vk.bin`, in the same directory as before. Write is `<path>.tmp`, `fflush`, `fsync`, rename, then a best-effort `fsync` of the parent directory. The write is skipped only when both the size and the XXH3-64 of the cache data equal the last write in the session. The pipeline cache must stay created without `VK_PIPELINE_CACHE_CREATE_EXTERNALLY_SYNCHRONIZED_BIT`.

## 5. JNI (bridges stay under 200 lines, `GATE-C7`)

| C++ file | Symbol | Kotlin (`com.xenia.fold7.nativebridge.NativeRuntime`) | Mapping |
|---|---|---|---|
| `bridges/lifecycle_jni.cpp` | `Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeRtSetFpsFloor(JNIEnv*, jclass, jint)` → `jint` | `external fun nativeRtSetFpsFloor(fps: Int): Int` | negative `fps` returns `XE_STATUS_INVALID_ARG` without calling Rust; otherwise `xe_rt_set_fps_floor((uint32_t)fps)`. |
| `bridges/driver_jni.cpp` | `Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeVulkanProbeDriver(JNIEnv*, jclass)` → `jstring` | `external fun nativeVulkanProbeDriver(): String` | the probe JSON on `XE_STATUS_OK`; otherwise the probe JSON with an added `"error_code": <status>` when one was written, else `{"error_code": <status>}`. Kotlin reads `lastError()` for the reason. Grows the buffer once on `XE_STATUS_OUT_OF_MEMORY`. |
| `bridges/driver_jni.cpp` | `Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeDriverImportZipPinned(JNIEnv*, jclass, jint zip_fd, jstring expected_sha256, jstring extract_root, jboolean pinned)` → `jstring` | `private external fun nativeDriverImportZipPinned(zipFd: Int, expectedSha256: String, extractRoot: String, pinned: Boolean): String`, wrapped by `NativeRuntime.driverImportZipPinnedJson` | `xe_driver_import_zip_fd_pinned(..., pinned == JNI_TRUE ? 1 : 0, ...)`; the import JSON on `XE_STATUS_OK`, else `{"error_code": <status>}`. The existing `nativeDriverImportZip` calls the same function with `pinned` 0. |

App-side Kotlin API (frontend): `RuntimeBridge.setFpsFloor(fps: Int): XeStatus`, `DriverBridge.probeVulkanDriverJson(): String`, `DriverBridge.importPinnedZip(zipFd: Int, pinnedSha256: String): DriverImportResult` (calls the pinned import with `pinned = true`), and `NativeRuntimeApi.setFpsFloor` / `probeVulkanDriverJson` / `driverImportZipPinnedJson` with the same meaning; fakes record calls and return scripted results.

## 6. Review outcomes (ADR-0013 Amendment 1)

Decision record: [ADR-0013 Amendment 1](../../adr/0013-turnip-adrenotools-sustained-30-and-pipeline-cache.md#amendment-1-2026-12-25-review-outcomes-trust-boundary-and-known-limits). Code status was checked against the working tree on 2026-12-25 after the fix rounds. "Implemented" means in the code, not verified on device.

### 6.1 Trust and verification semantics

- **Trust boundary.** The package checks of section 1.2 are compatibility and sanity checks. An imported driver is native code that runs in the app process; its static constructors can load anything. The boundary is the user's confirmation in the unverified-driver dialog.
- **`Verified`** in `xe_driver_list` and the import JSON means the package's SHA-256 equals the pin in the APK's `drivers/driver-manifest.json`, and nothing else. For the bundled package it means "pinned by the app", not a statement about who built it (ADR-0013 Amendment 1, point 11). A SHA-256 typed by the user is an integrity check: a match yields `Unverified`, a difference fails with `XE_STATUS_DRIVER_SHA_MISMATCH`.
- **Pinned import** (`xenia_android_ffi.h`, Rust `xenia-android-runtime`):

  ```c
  // pinned != 0 only for the APK's bundled package with the SHA-256 its asset
  // manifest pins; only such a driver is "verified". Any other package is
  // "unverified"; a typed SHA-256 only refuses a mismatch. An import never
  // changes the active driver.
  int32_t xe_driver_import_zip_fd_pinned(int32_t zip_fd,
                                         const uint8_t* expected_sha256_utf8,
                                         size_t expected_sha256_len,
                                         const uint8_t* extract_root_utf8,
                                         size_t extract_root_len, uint8_t pinned,
                                         uint8_t* out_json_buf, size_t buf_cap,
                                         size_t* out_len);
  ```

  `[CONTROL-PLANE]` Takes ownership of `zip_fd` on entry; on every path the fd is closed. Rules:
  - A non-empty `expected_sha256` must be 64 hex digits equal to the archive's; otherwise `XE_STATUS_DRIVER_SHA_MISMATCH`.
  - `pinned != 0` with an empty `expected_sha256` also returns `XE_STATUS_DRIVER_SHA_MISMATCH`.
  - `pinned != 0`: the driver is `verified` and bundled, and it may replace a package already installed under its id.
  - `pinned == 0`: the driver is `unverified`. An existing id with a different package returns `XE_STATUS_INVALID_ARG`, reason `driver <id> is already installed from a different package; delete it first`.
  - The id is `user-turnip-<first 32 hex digits of the package SHA-256>` in both cases.

  `xe_driver_import_zip_fd` (signature unchanged) is this call with `pinned` 0. Kotlin passes `pinned = true` only from `DriverManagerViewModel`'s bundled provisioning, with the manifest's `zip_sha256`.
- **Probe.** `driver_id == 18` is a functional signal (which driver answered; it catches the hook's silent fallback), not an integrity check.

### 6.2 Changed behaviour

| Area | Rule | Code status |
|---|---|---|
| Linker bypass | After patch 0001 the bypass removes BTI from the page of `libdl.so`'s `dlopen` and of the linker's `__loader_dlopen` for the rest of the process; the driver namespace is `ANDROID_NAMESPACE_TYPE_SHARED`, parented to `sphal`. Same UID and SELinux context. | Implemented (vendored source). |
| Patch 0003 | Both `mprotect` calls in the bypass fail closed (`linkernsbypass_load_status()` stays false, so `libhook_impl.so` refuses the load). The `memfd` holding the patched `libvulkan.so` is `MFD_CLOEXEC \| MFD_ALLOW_SEALING`; its writable mapping is unmapped and it is sealed `F_SEAL_WRITE \| F_SEAL_SHRINK \| F_SEAL_GROW \| F_SEAL_SEAL` before the load (a seal failure fails the load); the fd is closed afterwards. | Implemented (vendored source and patch file). |
| Exported symbols | `libadrenotools.so`: `adrenotools_open_libvulkan` only. `libhook_impl.so`: `init_hook_param`, `init_gsl`, `hook_android_dlopen_ext`, `hook_android_load_sphal_library` only. `hook_fopen` and the GSL allocation hooks are hidden; re-export them if file redirect or GPU-mapping import is ever enabled. `libmain_hook.so` has no version script. | Implemented (`adrenotools.map`, `hook_impl.map`). |
| Package checks (1.2) | `PT_DYNAMIC` from the program headers, consistent with the section headers; no `PT_LOAD` with `PF_W` and `PF_X`; no `DT_TEXTREL` / `DF_TEXTREL`; `DT_NEEDED` allowlist of nine (no `libutils.so`, no `libc++.so`). Failures: `XE_STATUS_DRIVER_ELF_INVALID`. | Implemented. |
| `meta.json` (1.2) | When present: strict parse (`meta_json.rs`): UTF-8, at most 64 KiB, one object, depth at most 16, no repeated top-level key. `libraryName` required and equal to the entry library's basename. `name` and `driverVersion` lose Unicode `Cf` and control characters before the 128-byte limit. Failures: `XE_STATUS_DRIVER_ELF_INVALID`. | Implemented. |
| `driver_id` | `user-turnip-<first 32 hex digits of the SHA-256>` (128 bits); a user import into an existing id with a different package returns `XE_STATUS_INVALID_ARG`; a pinned import may replace its own. | Implemented. |
| Import and selection | An import never sets the active driver; no selection means the device's own driver. Deleting the active driver, or a failed start, returns to the device driver. | Implemented. |
| Probe guards | The host's `probing` flag makes `xe_host_launch` refuse while a probe runs. Before probing, the runtime re-`stat`s the opened library (device, inode, size, modification time) and, if it changed, drops the custom driver: `XE_STATUS_DRIVER_LOAD_FAILED`, reason `driver <id> did not load: its library changed on disk after it was checked`. | Implemented. |
| Probe locking | `xe_rt_probe_vulkan_driver` holds the runtime's `OPEN_CUSTOM` lock across `xe_host_probe_vulkan`. A `vkCreateInstance` that never returns blocks the caller, and so `RuntimeLifecycle.start()`, with no timeout; force-stop recovers, and the crash guard then deactivates the driver. | Implemented; known limit. |
| Crash guard | Covers `xe_turnip_open_vulkan` and `xe_rt_probe_vulkan_driver` only. A crash in `vkCreateDevice` or the first draw is not guarded. A second marker was not built: Kotlin has no frame-presented signal to clear it on. | Implemented; known gap (ADR-0013 R13-11). |
| Failed probe | With the driver mapped, `DriverStartup.Failed.driverMapped` opens the Driver Manager's "Restart now" prompt (`RestartReason.RejectedDriverMapped`); the restart is user-confirmed. The active driver is already the device driver. | Implemented (user-confirmed, not automatic). |
| Start-up (Kotlin) | `TitleLauncher.launch` returns `DriverNotReady` until start-up has decided the driver. `XE_STATUS_ALREADY_INITIALIZED` from the open or the probe keeps the selection and reports it as not checked in this session. `driver.activeId` is committed off the main thread with the result checked. | Implemented. |
| `xe_host_save_pipeline_cache` (section 2) | `graphics_life_mutex` / `graphics_alive` gate; stop waits at most 1500 ms (`cache_save::STOP_TIMEOUT_MS`); works after a title ended by itself. | Implemented. |
| P20 (section 4) | Parent-directory `fsync` after the rename; skip only on equal size and XXH3-64. Patch queue tree `ea4a000de72911066c5b67bf9bdd1df5addb5cc8`. | Implemented. |
| Licences | A Gradle task in `app/build.gradle.kts` packages the root `THIRD_PARTY_NOTICES.md` as the asset `licenses/THIRD_PARTY_NOTICES.md`; `apk_audit.py` check `LIC` fails when it is missing or empty; shown in the "Open-source licences" dialog (Performance screen, About). | Implemented. |
