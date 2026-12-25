# ADR-0004: Turnip A8xx Loader & Driver Distribution

- **Status:** Proposed (Gate 2); decision 4 is amended by [ADR-0011](0011-emulator-host-and-vulkan-loader-baseline.md)
- **Date:** 2026-12-20
- **Inputs:** Gate 1 Decision #2, `UPSTREAM-AUDIT.md` (§3.2, §3.4), `PRD.md` v0.1 (`FR-DRV-1..7`, `NG-5`)

## Context
Adreno 830 on Galaxy Z Fold 7 can use Mesa Turnip A8xx (incorporating Mesa MRs `39874`, `44838`, `46551`; Mesa 26.3.2+, commit `>= 901c006e67bd5e467071c3643a95a618215b1020`) as a custom Vulkan driver. The phone's own driver (Vulkan API 1.3.284) rendered title `4156084E` without one. Linking `libvulkan.so` directly is forbidden (`NG-5`, `GATE-C6`). Additionally, `UPSTREAM-AUDIT.md` identified three critical constraints:
1. `bylaws/libadrenotools` (`8fae8ce`) has had no commits since 2024-09-10 and requires `useLegacyPackaging = true` with `hookLibDir == nativeLibraryDir`.
2. Mesa `tu_device.cc` does not advertise `VK_EXT_external_memory_host`, so `shared_memory_zero_copy` and `enable_host_buffer` must be disabled for bring-up.
3. Community Turnip A830 reports GMEM write-page-fault visual glitches mitigated by `TU_DEBUG=sysmem`.

## Decision
1. **Zero Direct `libvulkan.so` Linkage:** Compile all native code with `VK_NO_PROTOTYPES=1`. Apply Patch P1 (~10 LOC) to `vulkan_instance.cc` so Xenia accepts the `void*` loader handle injected by Rust `turnip_loader` instead of calling `dlopen("libvulkan.so")`.
2. **Vendored `libadrenotools`:** Vendor and pin `bylaws/libadrenotools @ 8fae8ce254dfc1344527e05301e43f37dea2df80` (with `liblinkernsbypass @ aa3975893d83ef1bc84c321ec60c65fbf1287887`) under `third_party/libadrenotools/` using `ADRENOTOOLS_DRIVER_CUSTOM` in an isolated linker namespace. Set `useLegacyPackaging = true` in `:app/build.gradle.kts`. `libadrenotools` is not in the tree (there is no `third_party/libadrenotools/`); see the Implementation Amendment and ADR-0011.
3. **Dual Distribution (Gate 1 Decision #2):**
   - **Bundled Default:** Ship one pinned, SHA-256-verified Turnip A8xx ZIP (built from Mesa `>= 901c006e67bd5e467071c3643a95a618215b1020` with MRs 39874, 44838, 46551) + `driver-manifest.json` inside `app/src/main/assets/drivers/` (the live manifest: `entry_library` `vulkan.ad08xx.so`, strict 64-hex lowercase `zip_sha256`, `sha256_status: "pinned"`, and `upstream_provenance`; a manifest with a pending-pin sentinel is rejected).
   - **User Import:** Allow importing community Turnip `.zip` packages via SAF in the in-app Driver Manager (ZIP-only in v1 per `OQ-13`).
4. **Security & Validation in `turnip_loader`:**
   - Compute SHA-256 of every ZIP; classify as `Verified` (matches manifest), `Unverified` (user ZIP, explicit opt-in), or `Mismatch` (blocked).
   - Reject Zip Slip (`..` or absolute paths), symlinks, > 32 entries, or > 64 MiB uncompressed total.
   - Verify the entry library (`vulkan.ad08xx.so` for the bundled driver; `libvulkan_freedreno.so` is also accepted) exists, passes its ZIP-entry CRC-32, and has a valid ELF64 AArch64 (`EM_AARCH64 = 183`) header (full 64-byte `Elf64_Ehdr` + `Elf64_Phdr` table, 16 KiB-aligned `PT_LOAD`, non-executable `PT_GNU_STACK`).
   - Extract strictly into app-private `filesDir/drivers/<driver_id>/` (staged in a `0o700` directory and atomically renamed; see Implementation Amendment).
   - On load or `vkCreateInstance` failure, automatically roll back to the previous known-good driver (or bundled Turnip) and surface a clear error; **never** silently fall back to system `libvulkan.so`.
5. **Turnip Bring-Up & Sysmem Toggle:**
   - Disable `shared_memory_zero_copy = false` and `enable_host_buffer = false` (Patch P9).
   - Expose `vulkan_mid_frame_submission_draws` via Patch P7 (~10 LOC).
   - Provide a `TU_DEBUG=sysmem` fallback toggle in Driver Manager / per-game config; `turnip_loader` records the toggle and `xe_rt_init` exports `TU_DEBUG=sysmem` once when the toggle is on.

## Implementation Amendment (v0.1.0-rc1, 2026-12-20)
Recorded after Phase 3 so this ADR matches the shipped code; the Decision above is otherwise unchanged.
- **Manifest:** `app/src/main/assets/drivers/driver-manifest.json` is the only manifest asset. It is validated by `contracts/driver-manifest.schema.json` (`sha256_status` is `const "pinned"`, `zip_sha256` matches `^[0-9a-f]{64}$`). The pending-pin sentinel appears only in negative tests that prove it is rejected (QA M-1, AS-4). `docs/architecture/contracts/examples/bundled-turnip-a8xx.manifest.json` mirrors the live manifest.
- **Bundled driver:** `turnip-a8xx-v26.0.0-rc08`, ZIP SHA-256 `27e400a39cae06ac22695d74b837449868f712c679662c5793776bd575eca3bd`, upstream `K11MCH1/AdrenoToolsDrivers` tag `v26.0.0-rc08` (asset `turnip_a8xx.zip`).
- **Extraction directory** is `<extract_root>/<driver_id>/` (driver IDs pass `is_safe_driver_id`, CR-M3), not `<sha256>`; registry state persists in `<extract_root>/.driver-registry.json` (QA M-3).
- **Loading** does not use `libadrenotools` (it is not vendored in v0.1.0-rc1). `turnip_loader` stages the validated `.so` into a sealed `memfd` and calls `android_dlopen_ext` with `ANDROID_DLEXT_USE_LIBRARY_FD` into a namespace parented to `sphal` (AS-1), because Android SELinux does not allow executing an `app_data_file`. See `docs/LESSONS-LEARNED-v0.1.md`. This path was not run on the phone: the stock driver was in use.
- **`TU_DEBUG=sysmem`** is recorded as an atomic flag (`apply_tu_debug_env`); `xe_rt_init` exports the environment variable once, before the host creates any thread, so a changed toggle reaches Mesa at the next process start (`CR-m7`). Whether Mesa honours it on a physical device is unverified.

## Consequences
- **Positive:** Rootless Turnip A8xx works out-of-the-box on first install while still letting power users test newer Turnip builds safely; Zip-Slip and corrupt drivers cannot brick startup; GMEM glitches have an immediate user escape hatch.
- **Negative:** Bundled Turnip ZIP adds ~3–6 MiB to APK size and requires Mesa MIT notice in `THIRD_PARTY_NOTICES.md`; `libadrenotools` linker-namespace hooks are unverified on a device (the custom-driver path was not run on the phone); the bundled package cannot be activated without a hooked loader (ADR-0011).

## Alternatives Considered
- **User-import-only:** Rejected by Gate 1 Decision #2 (worse first-run UX).
- **Bare `.so` import:** Rejected per `OQ-13` (no manifest metadata).

## Verification
- `GATE-C6` (`check-no-libvulkan.sh`); host unit tests for SHA-256 verification, Zip Slip / symlink / bomb rejection, ELF64 AArch64 validation, `TU_DEBUG=sysmem` env handling, and rollback state machine.

## Amendment 1 (2026-12-25): libadrenotools vendored and patched; rollback goes to the device driver

Full record: [ADR-0013](0013-turnip-adrenotools-sustained-30-and-pipeline-cache.md). Contract: [`turnip-adrenotools-and-sustained-30.md`](../contracts/ffi/turnip-adrenotools-and-sustained-30.md). Not implemented; nothing here is verified on a device.

### Context

- The owner decided on 2026-12-25 to vendor libadrenotools so the bundled Turnip package can be used.
- Upstream liblinkernsbypass at the decision 2 pin runs a library constructor that makes a page RWX (`EC-3`) and crashes apps with `SIGILL` on Android 17 builds with BTI. The fixes are open upstream PRs (`bylaws/liblinkernsbypass#6`, `bylaws/libadrenotools#27`).
- libadrenotools' hook falls back to the device's own driver without an error when the custom driver fails to load, so "never silently fall back" cannot be enforced at load time; it has to be checked afterwards.
- The bundled binary reports `Mesa 26.0.0-devel (git-9a720fe0e4)`. Decision 3's "Mesa `>= 901c006e…`" was not checked against it.

### Decision

1. **Decision 2 is carried out** with the pins it names, plus two vendored patch files that apply the two PRs above. Only the loader, hook and linker-namespace sources are copied (no `bcenabler`, no file-redirect or GPU-allocation hooks). They build as three separate shared libraries (`libadrenotools.so`, `libhook_impl.so`, `libmain_hook.so`) that nothing links. `turnip_loader` `dlopen`s `libadrenotools.so` only when a custom driver is selected. `useLegacyPackaging = true` is now required, because `nativeLibraryDir` is libadrenotools' hook directory. The sealed-`memfd` + `sphal` loader of the Implementation Amendment is removed.
2. **Decision 4, last bullet, is replaced.** A load failure, a `vkCreateInstance` failure, or a probe that does not report `VK_DRIVER_ID_MESA_TURNIP` rolls back to **the device's own driver** (no active custom driver). It does not roll back to a previous Turnip package. The failure is never silent: the reason is named in `xe_rt_last_error` and shown in the Driver Manager. Success is decided by `VkPhysicalDeviceDriverProperties::driverID`, not by a non-NULL handle. This aligns ADR-0004 with ADR-0011 decision 4.
3. **Decision 4 gains package checks:**
   - exactly one ELF entry;
   - the entry library exports `HMI`;
   - a `DT_NEEDED` allowlist without `libvulkan.so`;
   - `meta.json` `libraryName` equals the entry library;
   - the library's own SHA-256 is recorded at import and re-checked before every load.
4. **Changing the active driver needs an app restart.** The driver is opened once, at start-up, before any title, with a crash guard: if the previous start with a driver did not finish, that driver is deactivated.
5. **Kill switch:** `debug.xf7.custom_driver=0` turns custom drivers off.

### Consequences

- **The Implementation Amendment's "Loading" bullet no longer describes the design.** Its claim that SELinux forbids executing an `app_data_file` is restated as unverified risk R13-3. libadrenotools loads the driver from `filesDir`.
- Decision 3's Mesa minimum needs reconciling with the binary's own version string (ADR-0013 risk R13-2).
- 16 KiB `PT_LOAD` alignment stays mandatory for imported drivers (`NG-6`), so some community packages are refused.

### Verification

- Host: the `zip_safe` and registry unit tests of ADR-0013's work split.
- `apk_audit.py` `CHECKS=C4,C5,C6,APK,ADT` on the APK.
- On device: ADR-0013 device checks 1, 2, 5 and 6.
