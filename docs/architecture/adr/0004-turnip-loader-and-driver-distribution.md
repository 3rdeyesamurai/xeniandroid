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
