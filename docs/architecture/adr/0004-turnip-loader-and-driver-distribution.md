# ADR-0004: Turnip A8xx Loader & Driver Distribution

- **Status:** Proposed (Gate 2)
- **Date:** 2026-12-20
- **Inputs:** Gate 1 Decision #2, `UPSTREAM-AUDIT.md` (§3.2, §3.4), `PRD.md` v0.1 (`FR-DRV-1..7`, `NG-5`)

## Context
Adreno 830 on Galaxy Z Fold 7 requires Mesa Turnip A8xx (incorporating Mesa MRs `39874`, `44838`, `46551`; Mesa 26.3.2+, commit `>= 901c006e67bd5e467071c3643a95a618215b1020`) for Vulkan 1.4 features needed by Xenia. Linking `libvulkan.so` directly is forbidden (`NG-5`, `GATE-C6`). Additionally, `UPSTREAM-AUDIT.md` identified three critical constraints:
1. `bylaws/libadrenotools` (`8fae8ce`) has had no commits since 2024-09-10 and requires `useLegacyPackaging = true` with `hookLibDir == nativeLibraryDir`.
2. Mesa `tu_device.cc` does not advertise `VK_EXT_external_memory_host`, so `shared_memory_zero_copy` and `enable_host_buffer` must be disabled for bring-up.
3. Community Turnip A830 reports GMEM write-page-fault visual glitches mitigated by `TU_DEBUG=sysmem`.

## Decision
1. **Zero Direct `libvulkan.so` Linkage:** Compile all native code with `VK_NO_PROTOTYPES=1`. Apply Patch P1 (~10 LOC) to `vulkan_instance.cc` so Xenia accepts the `void*` loader handle injected by Rust `turnip_loader` instead of calling `dlopen("libvulkan.so")`.
2. **Vendored `libadrenotools`:** Vendor and pin `bylaws/libadrenotools @ 8fae8ce254dfc1344527e05301e43f37dea2df80` (with `liblinkernsbypass @ aa3975893d83ef1bc84c321ec60c65fbf1287887`) under `third_party/libadrenotools/` using `ADRENOTOOLS_DRIVER_CUSTOM` in an isolated linker namespace. Set `useLegacyPackaging = true` in `:app/build.gradle.kts`.
3. **Dual Distribution (Gate 1 Decision #2):**
   - **Bundled Default:** Ship one pinned, SHA-256-verified Turnip A8xx ZIP (built from Mesa `>= 901c006e67bd5e467071c3643a95a618215b1020` with MRs 39874, 44838, 46551) + `bundled-turnip-a8xx.manifest.json` inside `app/src/main/assets/drivers/`.
   - **User Import:** Allow importing community Turnip `.zip` packages via SAF in the in-app Driver Manager (ZIP-only in v1 per `OQ-13`).
4. **Security & Validation in `turnip_loader`:**
   - Compute SHA-256 of every ZIP; classify as `Verified` (matches manifest), `Unverified` (user ZIP, explicit opt-in), or `Mismatch` (blocked).
   - Reject Zip Slip (`..` or absolute paths), symlinks, > 32 entries, or > 64 MiB uncompressed total.
   - Verify `libvulkan_freedreno.so` exists and has a valid ELF64 AArch64 (`EM_AARCH64 = 183`) header.
   - Extract strictly into app-private `filesDir/drivers/<sha256>/`.
   - On load or `vkCreateInstance` failure, automatically roll back to the previous known-good driver (or bundled Turnip) and surface a clear error; **never** silently fall back to system `libvulkan.so`.
5. **Turnip Bring-Up & Sysmem Toggle:**
   - Disable `shared_memory_zero_copy = false` and `enable_host_buffer = false` (Patch P9).
   - Expose `vulkan_mid_frame_submission_draws` via Patch P7 (~10 LOC).
   - Provide a `TU_DEBUG=sysmem` fallback toggle in Driver Manager / per-game config; `turnip_loader` sets/clears `TU_DEBUG` prior to `adrenotools_open_libvulkan`.

## Consequences
- **Positive:** Rootless Turnip A8xx works out-of-the-box on first install while still letting power users test newer Turnip builds safely; Zip-Slip and corrupt drivers cannot brick startup; GMEM glitches have an immediate user escape hatch.
- **Negative:** Bundled Turnip ZIP adds ~3–6 MiB to APK size and requires Mesa MIT notice in `THIRD_PARTY_NOTICES.md`; `libadrenotools` linker-namespace hooks on Android 16 / One UI 8 remain unverified until device sideload.

## Alternatives Considered
- **User-import-only:** Rejected by Gate 1 Decision #2 (worse first-run UX).
- **Bare `.so` import:** Rejected per `OQ-13` (no manifest metadata).

## Verification
- `GATE-C6` (`check-no-libvulkan.sh`); host unit tests for SHA-256 verification, Zip Slip / symlink / bomb rejection, ELF64 AArch64 validation, `TU_DEBUG=sysmem` env handling, and rollback state machine.
