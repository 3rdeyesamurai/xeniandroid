# libadrenotools (vendored, patched)

Loads a custom Vulkan driver (the bundled Turnip package) through a private, hooked copy of the system Vulkan loader.
Decision record: [ADR-0013](../../docs/architecture/adr/0013-turnip-adrenotools-sustained-30-and-pipeline-cache.md).
Licenses: `THIRD_PARTY_NOTICES.md`, section "C and C++ libraries shipped in the APK".

| Upstream | Commit | License |
|---|---|---|
| <https://github.com/bylaws/libadrenotools> | `8fae8ce254dfc1344527e05301e43f37dea2df80` (2024-09-10) | BSD-2-Clause (`LICENSE`) |
| <https://github.com/bylaws/liblinkernsbypass> (submodule `lib/linkernsbypass` of the commit above) | `aa3975893d83ef1bc84c321ec60c65fbf1287887` | BSD-2-Clause (`lib/linkernsbypass/LICENSE`) |

`src/hook/kgsl.h` is the Qualcomm KGSL kernel UAPI header (`GPL-2.0 WITH Linux-syscall-note`), as upstream ships it.

## What is copied

Only the files the build uses: `LICENSE`, `include/adrenotools/{driver.h,priv.h}`, `src/driver.cpp`,
`src/hook/{hook_impl.cpp,hook_impl.h,hook_impl_params.h,kgsl.h,main_hook.c}`, and
`lib/linkernsbypass/{LICENSE,android_linker_ns.cpp,android_linker_ns.h,elf_soname_patcher.cpp,elf_soname_patcher.h}`.
Not copied: `src/bcenabler.cpp` (maps an RWX page), `src/bcenabler_patch.s`, `gen/`, `src/hook/file_redirect_hook.c`,
`src/hook/gsl_alloc_hook.c`, `tools/`, and upstream's `CMakeLists.txt` files. The copied sources are committed with
the patches below already applied.

## Patches (`patches/`)

| File | Content | Why |
|---|---|---|
| `0001-linkernsbypass-resolve-on-first-use.patch` | [bylaws/liblinkernsbypass#6](https://github.com/bylaws/liblinkernsbypass/pull/6) at `6b3451824a4cc7a2859f3b2306661987d522c5e6` | Removes the library constructor (it crashes apps at start on Android 17 builds with BTI), drops `PROT_WRITE` from both `mprotect` calls (upstream made a stack page RWX, `EC-3`), strips BTI from the real target page, bounds the instruction scan to 32. |
| `0002-hook-impl-check-load-status.patch` | [bylaws/libadrenotools#27](https://github.com/bylaws/libadrenotools/pull/27) at `2b227dd57b39e5ff29112e734ea05458b21161cf` | `libhook_impl.so` has its own copy of liblinkernsbypass, which now resolves on first use, so it checks `linkernsbypass_load_status()` before using it. |
| `0003-linkernsbypass-seal-memfd-and-check-errors.patch` | This repository's own (AppSec M1, M3); not sent upstream | `elf_soname_patch` unmaps its `PROT_WRITE`/`MAP_SHARED` mapping after patching, checks `MAP_FAILED` and `open() < 0`, closes its fds and bounds-checks the ELF headers it walks. The memfd is created `MFD_CLOEXEC \| MFD_ALLOW_SEALING`, sealed `F_SEAL_WRITE \| F_SEAL_SHRINK \| F_SEAL_GROW \| F_SEAL_SEAL` before `android_dlopen_ext` (a seal failure fails the load) and closed after it. Both `mprotect` calls fail closed. |

0001 and 0002 are open upstream. When they are merged, re-pin to the merge commits and delete those patch files;
0003 must then be regenerated against the new pins.

## Build

`CMakeLists.txt` (this repository's own) defines three shared libraries and nothing else: `libadrenotools.so`
(`src/driver.cpp` + liblinkernsbypass), `libhook_impl.so` (`src/hook/hook_impl.cpp` + liblinkernsbypass, hidden
visibility, no `-z global`) and `libmain_hook.so` (`src/hook/main_hook.c`, `-z global`, needs `libhook_impl.so`).
The version scripts `adrenotools.map` and `hook_impl.map` limit the exports to what is `dlsym`'d or bound:
`adrenotools_open_libvulkan`, and `init_hook_param`, `init_gsl`, `hook_android_dlopen_ext`,
`hook_android_load_sphal_library`.
`emulator-core/src/main/cpp/CMakeLists.txt` adds this directory after `cmake/android-ndk.cmake`, so all three get the
wrapper's `-march` (no SVE), 16 KiB page-size link flags and `c++_static`. Nothing links them: `turnip_loader`
`dlopen`s `libadrenotools.so` only when a custom driver is selected, and libadrenotools loads the two hooks from
`nativeLibraryDir`, which is why `app/build.gradle.kts` must keep `useLegacyPackaging = true`.
`apk_audit.py CHECKS=ADT` checks the packaging, the `DT_NEEDED` entries and that no `PT_LOAD` is writable and
executable.

## Re-vendoring

`revendor.sh` does the whole procedure: clone both pins, copy the file list above, `git apply` the patches in order,
and write the result here. `revendor.sh --check` does the same into a scratch directory and fails when the result
differs from this directory (`ci-local.sh` gate `ADTv`; it fails when the pins cannot be fetched, or reports SKIP if
`REVENDOR_ALLOW_OFFLINE=1` is set, and
`ADRENOTOOLS_URL` / `LINKERNSBYPASS_URL` may point to local clones). To move a pin: change the commit in
`revendor.sh`, regenerate or drop the patches, run `revendor.sh`, then `revendor.sh --check`, and update this file,
`third_party/README.md` and `THIRD_PARTY_NOTICES.md`. `.gitattributes` keeps every file here LF so the check holds on
Windows checkouts.
