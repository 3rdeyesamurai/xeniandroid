# Xenia Fold 7 APK — Phase 0 Upstream Viability Audit

Author: Codebase Navigator (read-only) · Date: 2026-12-20 (America/New_York) · Ask: ask-r7dy53 · Context: `FIRM-EXECUTION-PLAN.md`
Method: shallow clones in `/tmp/xenia-audit/` (nothing in the project dir touched except this file), partial-history clones for `git log`, Mesa GitLab API/raw files. **Nothing was built or run** (no NDK / no device in this audit) — build/runtime claims are static-analysis only and are marked *[unverified]* where they need a device.

## 0. Inspected revisions

| Repo | Branch | HEAD inspected | HEAD time |
|---|---|---|---|
| https://github.com/xenia-canary/xenia-canary | `canary_experimental` (default) | `1abdb0bbe12fca29a9af2695385fdea91964d6cd` | 2026-12-19 13:33 ET |
| https://github.com/has207/xenia-edge | `edge` (default; 111 branches, rest are topic/PR branches) | `8f8d7a3c70a388715e58161fdddbc98f921d0b8a` | 2026-12-19 12:56 ET |
| https://github.com/bylaws/libadrenotools | `master` | `8fae8ce254dfc1344527e05301e43f37dea2df80` (2024-09-10, last commit) | — |
| …submodule bylaws/liblinkernsbypass | `master` | `aa3975893d83ef1bc84c321ec60c65fbf1287887` (2024-09-07) | — |
| https://github.com/fujitsu/xbyak_aarch64 (submodule in both, same pin) | — | `59c6a7e7368cd2dbb07c46abe83239ace4d58849` (v1.1.3-12, 2025-09-10) | — |
| Mesa (gitlab.freedesktop.org/mesa/mesa) | `main` + tags | latest tag `mesa-26.3.2` (2026-12-09) | — |

Both repos share the A64 origin commit `883c2030d06dfb4f83f4fbe8ac75dad9e61ae911` ("[ARM64] Initial commit for arm64 backend", 2026-03-21). Edge is a Canary-derived fork ("evolved far beyond Canary", per its README); both are BSD-3 (Ben Vanik).

## Integration in this repository

The sections below are findings about upstream at the inspected revisions. How this repository integrates upstream:

- The core is `has207/xenia-edge` at `8f8d7a3c70a388715e58161fdddbc98f921d0b8a` (ADR-0001). `xenia-canary` is not used; the base profile keeps the file name `xenia-canary.config.toml`.
- Upstream is fetched and patched at build time, not vendored and not a submodule. The patch queue and the resulting tree hash are listed in `third_party/patches/xenia/README.md`.
- Audio output is the host's `RustAudioDriver` (`emulator-core/src/main/cpp/host/host_audio.cc`), which needs no upstream change. No `apu/android` driver and no `--apu=android` option exist in the tree.
- `vulkan_mid_frame_submission_draws` is a cvar added by P7; the value in the base profile is 1312, not 1300.
- libadrenotools is not vendored. The Rust runtime opens the Android system loader at run time and P1 reads that handle; the bundled Turnip package needs a hooked loader and cannot be used (ADR-0011).

## 1. Recommendation (TL;DR)

**Base on `has207/xenia-edge`, branch `edge`, pinned to `8f8d7a3c70a388715e58161fdddbc98f921d0b8a`, carried as a fetched checkout with a patch queue (not vendored). Keep `xenia-canary/canary_experimental @ 1abdb0bb…` as the documented fallback.**

Why edge (verified in code):
1. **16 KB host pages are an explicit, tested feature in edge, partial in Canary.** Edge: `ca42e669c…` (host-page-aware protect/commit on Linux), `bb106c546…` + `a415998b6…` (user-mode window on 16 KB hosts via 4 KB translation tables + arm64 load/store emulator), plus `7acf88d59…`. Canary has only the first heap-ops commit (`acb215696…`) and still has `ShouldSkipHostCommit() → true` whenever `page_size() > 0x1000` (`src/xenia/memory.cc:108-117`), i.e. guest protections are silently dropped on 16 KB hosts (the bug edge fixed in `ca42e669c`).
2. **A64 backend is far more active/complete**: 32 non-merge commits touching `cpu/backend/a64` since 2026-10-01 in edge vs 4 in Canary; edge adds inline `CNTVCT_EL0` LOAD_CLOCK, LSE paths, short-branch/encoded-indirection call tables, `DeadCRStoreEliminationPass`, `PreemptCheckInjectionPass`, VEC128 context promotion (default on).
3. **Vulkan**: edge has `VK_KHR_dynamic_rendering` (default on), draw-count-bounded mid-frame submission (`EndSubmissionIfGpuStarved`), and a single FBO-only render-target path (FSI removed 2026-12-16, `b27f2a935…`). Canary still carries FSI + classic render passes, and has no draw-count mid-frame submit.
4. **Linux code-cache W^X dual mapping is more robust** (edge has a fallback path when the fixed VA 0x80000000/0xA0000000 range is unavailable; Canary hard-fails).

Costs / risks of edge (must be accepted knowingly):
- Single-maintainer experimental fork: README says "there are always regressions". `AGENTS.md` states the maintainer rejects drive-by PRs; README FAQ: ARM64 Linux/Windows builds are deliberately not offered. **Upstreaming Android patches is not a realistic plan — we carry a patch queue.** Churn is high (3,129 non-merge commits in 2026 YTD vs 1,096 in Canary) → pin a SHA, rebase on a schedule, not continuously.
- Edge's desktop app is **wxWidgets** (`src/xenia/app`, `ui/*_wx.cc`); `third_party/CMakeLists.txt:1248` skips wx on Android. We link the core static libs and never use `xenia-app` (fits the Rust/Kotlin host design anyway).
- Edge removed the debugger/pause/savestates (`349becab7…`, 2026-11-26) and always runs guest threads on fibers (`b11299423…`, boost.context asm; arm64 AAPCS64 variant — *[unverified]* on Android).

Choose **Canary instead** only if you want the smaller, org-maintained diff surface and accept doing the 16 KB / Vulkan / clock work yourselves (see §3 comparison tables).

## 2. Plan-vs-upstream discrepancies Engineering Director should fix before Gate 2

| # | Plan says | Upstream reality (both repos unless noted) |
|---|---|---|
| 1 | `x19` = PPCContext, `x20` = virtual_membase | **x19 = A64BackendContext, x20 = PPCContext*, x21 = membase** (`a64_emitter.h:74/82,129-131,164-166`; backend ctx sits immediately before PPCContext). Allocatable GPRs are only **x22–x28 (7)**; vec **v4–v31 (28)**; scratch x0–x17 (+v0–v3). Changing this convention is a deep, high-risk rewrite — adopt upstream's. |
| 2 | `render_target_path_vulkan = "fbo"` | Canary: cvar exists, values `fbo` / `fsi` / `any`; **default `""` already selects host render targets (FBO)** (`vulkan_render_target_cache.cc:34,219`). Edge: **cvar removed**; FBO is the only Vulkan path. "rov" is the D3D12 term; Vulkan's alternative is "fsi". |
| 3 | `vulkan_mid_frame_submission_draws = 1300` | **Does not exist in either repo** (this repository's P7 adds the cvar; the value in its base profile is 1312). Edge hard-codes `kMinDraws=128`, `kDrawsPerCheck=16`, `kMaxQueuedSubmissions=1` in `EndSubmissionIfGpuStarved()` (`vulkan_command_processor.cc:2668`) and has `submit_on_primary_buffer_end`. Canary submits only on swap/readback/resolve/scratch needs. A new cvar is a ~10 LOC patch on edge. |
| 4 | "512 MiB memfd physical aliases" | Upstream creates **one memfd of 0x120000000 (+granularity) bytes** (4 GiB guest virtual + 512 MiB physical) and maps views at `1<<n` (n = 32..63) (`memory.cc:225-250`). Sparse, but it is a 4.5 GiB file. |
| 5 | `MRS CNTVCT_EL0 × 125/48` inline | Present **only in edge** (`a64_seq_memory.cc:650-690`), gated by `clock_no_scaling && clock_source_raw`; ratio is computed at emit time = 50 MHz guest (`emulator.cc:341`) / `CNTFRQ_EL0`; 125/48 is correct only if CNTFRQ_EL0 = 19.2 MHz *[verify on Oryon]*. Otherwise falls back to a helper call. Edge also has `inline_loadclock` (cached tick read). Canary: helper call only. |
| 6 | "HIR context promotion & DSE" | `DeadStoreEliminationPass` is **commented out in both** (`ppc_translator.cc`, no source file). Dead context stores are stripped inside `ContextPromotionPass` (`store_all_context_values=false`). **Canary excludes VEC128 from promotion** (`context_promotion_pass.cc:116,124,149`; re-enable was reverted 2026-09-05, `0e1307bd2`). **Edge promotes VEC128 by default** (`context_promote_vec128=true`) and adds `DeadCRStoreEliminationPass`. |
| 7 | "existing Android build" | Neither has a buildable Android CMake path. `android/android_studio_project` in both is the **2022 Premake/ndk-build** leftover (`ndkVersion 25.0.8775105`, `NDK_APPLICATION_MK:=../../../build/xenia.Application.mk`, Gradle 7.3.3); `premake5.lua` no longer exists. Canary's CI Android job is commented out (`Orchestrator.yml:74`). Edge android dir last touched 2022-07-17 (`273a489e2`). Android-specific *source* still exists (`ui/*_android.cc`, `base/filesystem_android.cc`, `main_android.cc`, `cvar_android.cc`, `system_android.cc`, `instance_khr_android_surface.inc`). |
| 8 | Turnip pins MR 39874 / 44838 / 46551 | All three verified **merged to Mesa `main`**: !39874 "freedreno/common: set up a830 properties" (2026-02-17, `9da2ebf0…`); !44838 "tu/kgsl: A bunch of fixes for KGSL sync" (2026-10-08, `a51a4189…`); !46551 "fix A8XX VPC position cache size typos" (2026-11-20, `901c006e…`). !46551 landed after `mesa-26.3.0` (2026-11-09) → pin a `main` SHA ≥ `901c006e67bd5e467071c3643a95a618215b1020` or confirm a 26.3.x backport. |

## 3. Area findings

### 3.1 A64Backend, AAPCS64, xbyak_aarch64, HIR passes

| Item | xenia-canary | xenia-edge |
|---|---|---|
| `cpu/backend/a64` size | ~13.2k LOC | ~17.0k LOC |
| A64 commits since 2026-01-01 / since 2026-10-01 (path-limited) | 45 (incl. merges) / 4 non-merge | 166 (incl. merges) / 32 non-merge |
| Opcode coverage vs x64 | every x64 `EMITTER_OPCODE_TABLE` opcode has an a64 table (120 vs 113) | same (131 vs 124) |
| xbyak_aarch64 | submodule `59c6a7e7…` v1.1.3-12 | same pin |
| FP / FPCR | lazy FPCR switching, FZ detect (`platform_arm64.cc`) | same + short-branch retry, no-stackpoint leaf functions |
| Call/indirection | fixed VA table only | fast fixed-VA path **or** encoded rel32 path (`code_cache_base.h:195-330`) |
| Atomics | `kA64EmitLSE` flag defined, detected via HWCAP_ATOMIC | LSE actually used (`a64_backend.cc:956`, `a64_seq_memory.cc:842,883`) |
| LOAD_CLOCK | helper call | inline `mrs CNTVCT_EL0` + mul/udiv, or cached tick |
| HIR passes (`ppc_translator.cc`) | ControlFlow(+Simplification), ContextPromotion, Simplification, ConstantPropagation, DCE, RegAlloc, Finalization | + **PreemptCheckInjection**, + **DeadCRStoreElimination**, VEC128 promotion on |

**SVE/SVE2 (Oryon has none):** *no source file in either repo references `ZReg`/`PReg`/SVE mnemonics*; the emitter only emits instructions it explicitly calls, so no SVE is generated. xbyak_aarch64 *can* emit SVE (209 `sve` hits in `xbyak_aarch64_gen.h`) — harmless unless called. Neither CMake sets `-march`/`-mcpu` (baseline armv8-a), so the compiler won't auto-vectorise to SVE. `Xbyak_aarch64::util::Cpu` (used only in `base/platform_arm64.cc:42` to read HWCAP_ATOMIC) probes `/sys/devices/system/cpu/cpu0/{cache,regs}` and `prctl(PR_SVE_GET_VL)` only if HWCAP_SVE; failure paths are mostly soft (`fopen` NULL → empty), but a `regcomp` failure throws. **Patch (optional, ~8 LOC): replace with `getauxval(AT_HWCAP) & HWCAP_ATOMICS`.** Enforce "zero SVE" with the planned `llvm-objdump` scan on the .so **plus** a capstone test over JIT output (a static scan cannot see JIT bytes).

**AAPCS64 / X18:** convention in both: thunks save x19–x28, x29/x30 and full q8–q15 (`a64_stack_layout.h`, THUNK_STACK_SIZE 224); `EmitGuestToHostThunk` spills the 28 allocatable vector regs around host calls (a cost; edge adds scratch-only helper blobs, e.g. `EmitVRsqrtefpHelper`, to avoid it). Code comments list **x0–x18 as scratch**, but a grep for literal `x18/w18` finds **no emitted use** (only comments and `QReg(18)`), and the GPR allocator only hands out x22–x28. So today's JIT does not touch the Android platform register (x18, reserved for ShadowCallStack per Android ABI docs *[not re-verified here]*), but nothing enforces it. **Patch (~5-10 LOC):** fix the comments to "x0–x17" and add a debug assert/capstone unit test forbidding x18/w18.

**Context pointer:** see §2 row 1 — the plan's register map must be changed to upstream's (x19 backend ctx, x20 ctx, x21 membase).

### 3.2 Vulkan: FBO path, loader, mid-frame submission

- **FBO**: see §2 rows 2–3. Canary default already = host render targets; edge = FBO only. Tile-based note: both use `VK_ATTACHMENT_LOAD_OP_LOAD` for EDRAM-emulating attachments (`vulkan_render_target_cache.cc:1692-1826` in edge), i.e. GMEM loads/stores on every render-pass break — hence the value of fewer submissions/pass splits on Adreno. Edge uses `vulkan_dynamic_rendering` (default true; Turnip exposes `KHR_dynamic_rendering` + `_local_read`, `tu_device.cc:242-243`). Canary has no dynamic rendering.
- **Loader / VK_NO_PROTOTYPES**: both define `VK_NO_PROTOTYPES` in `ui/vulkan/vulkan_api.h:16-17`; **no direct libvulkan linkage on Linux/Android** — `VulkanInstance::Create` does `dlopen("libvulkan.so", RTLD_NOW|RTLD_LOCAL)` then `dlsym(vkGetInstanceProcAddr, vkDestroyInstance)` and everything else via `vkGetInstanceProcAddr` (canary `vulkan_instance.cc:54-80`; edge `:67-107`). **Single patch point for `adrenotools_open_libvulkan`**: let the host inject the `void*` it returns instead of calling `dlopen` (~10 LOC; identical in both). In this repository the host is the system loader and the handle comes from the Rust runtime (P1). Prototype: `void* adrenotools_open_libvulkan(int dlopenMode, int featureFlags, const char* tmpLibDir, const char* hookLibDir, const char* customDriverDir, const char* customDriverName, const char* fileRedirectDir, void** userMappingHandle)`. Needs `useLegacyPackaging=true` and `hookLibDir == nativeLibraryDir` (header comment).
- **Device requirements**: hard-requires `independentBlend`; sparse binding is optional (falls back to a 512 MB buffer, `vulkan_sparse_shared_memory`). Turnip/KGSL advertises sparse only if the kernel supports virtual BOs (`tu_knl_kgsl.cc:2209`).
- **Zero-copy trap (edge)**: `shared_memory_zero_copy` defaults **true on ARM64** and `enable_host_buffer` true; both rely on `VK_EXT_external_memory_host`. **Mesa `tu_device.cc` on `main` does not advertise it** (only `EXT_external_memory_dma_buf`), so edge should fall back — but explicitly set both false for Android bring-up and test. Imported ranges skip `mprotect` (`ShouldSkipHostCommit`/`skip_host_protect`), which interacts with write-watching.
- **Mid-frame submission**: edge only (above). Canary: patch needed — add draw counter + `EndRenderPass(); EndSubmission(false)` hook in the draw path (~60–100 LOC, estimate); edge: promote 3 constants to cvars (~10 LOC).

### 3.3 memfd / W^X / 16 KB pages

| Topic | xenia-canary | xenia-edge |
|---|---|---|
| Shared-memory backing on Android | `ASharedMemory_create` (dlsym from libandroid) or `/dev/ashmem` (`memory_posix.cc:30-75,272-293`); direct `memfd_create` only under `XE_PLATFORM_GNU_LINUX` (TODO "check memfd on API 30+") | same |
| Dual-mapped JIT | `CodeCacheBase::Initialize` maps one file at RX base 0xA0000000 and RW base = exec+size when `IsWritableExecutableMemoryPreferred()` is false | same, plus OS-chosen fallback and encoded indirection |
| **Default is RWX** | `writable_executable_memory` cvar default **true** and `IsWritableExecutableMemorySupported()` returns true on POSIX → RWX shared mapping unless disabled | same |
| 16 KB heap handling | partial (`acb215696`); commit skipped when page>4 KB | full (`7acf88d59`, `ca42e669c`), user-mode window (`bb106c546`, `a415998b6`) |
| 0xE0000000 "+0x1000" alias | `host_address_offset=0x1000` if `allocation_granularity()>0x1000` (auto on 16 KB); **but** `a64_seq_memory.cc:127,143` MMIO slow-path helpers add 0x1000 *unconditionally* (wrong on 4 KB hosts) | conditional everywhere (`NeedsPhysicalRemap()`, `a64_seq_util.h:301`) |
| GPU shared-memory watch granularity | `page_size_log2_ = log2(host page)` → 16 KB watch pages (4× coarser) | same (plus `RecordGpuWrite`) |
| Writewatch / fault path | `exception_handler_posix.cc` parses ARM64 `esr_context` (WnR) for SIGSEGV | same + SIGBUS, resume-trap |
| Fixed-VA requirement | indirection table @ 0x80000000 (0x1FFFFFFF), code RX @ 0xA0000000 (0x0FFFFFFF) **required** | fast path same; else falls back to OS-chosen |
| Guest memory | one file, views at `1<<n`, n=32..63 (Android arm64 kernels commonly 39-bit VA → n ≤ 38 *[verify on Fold 7]*) | same |
| I-cache | `__builtin___clear_cache` on the **write** alias (`code_cache_base.h:251`) | same (`:592`) |

SELinux note *[unverified on-device]*: RWX file/shmem mappings are the classic denial on Android. Dual RW/RX views of the same memfd are the workable pattern; the plan's M2 exit criterion already tests it. Cheap mitigation: default `writable_executable_memory=false` on Android (3 LOC); feed the memfd from Rust `page_size`/memfd helpers; call `FlushCodeRange` on the RX alias too (~5 LOC; ARMv8 I-caches are PIPT/VIPT so the RW-alias flush usually works, but flushing the executed VA is safer).

16 KB ELF alignment: neither CMake sets `-Wl,-z,max-page-size`; all deps (ffmpeg, capstone, SDL, boost_context, fmt…) are built from source in-tree, so one global link flag covers them. libadrenotools/linkernsbypass use runtime `getpagesize()` (no hardcoded 4 KB), but their hooks `mprotect` bionic's `dlopen` page to RWX and rely on private linker namespace APIs *[verify on Android 16 / One UI 8]*.

### 3.4 libadrenotools and Turnip A8xx

- **libadrenotools** (`8fae8ce…`): API above; arm64-v8a only (CMake `FATAL_ERROR` otherwise); builds `adrenotools`, `main_hook`, `file_redirect_hook`, `gsl_alloc_hook`, `hook_impl`; no commits since 2024-09-10 → **unmaintained since before A8xx / Android 15-16; vendor and pin it, expect to patch.** (This repository does not vendor it.) Hooks include a KGSL ioctl layer (`src/hook/kgsl.h`, `gsl_alloc_hook.c`) — compatibility with Snapdragon 8 Elite's KGSL is *[unverified]*; the plain custom-driver path (`ADRENOTOOLS_DRIVER_CUSTOM`) doesn't need it. `adrenotools_import_user_mem` is not needed for Turnip.
- **Mesa Turnip A830 (verified in `freedreno_devices.py` / `tu_device.cc` on main)**: `GPUId(chip_id=0x44050001, "Adreno (TM) 830") # KGSL` (+0xffff44050000/1; 831 at 0x44050100); `CHIP.A8XX`, **`gmem_size = 12 MiB`**, `num_ccu=6`, `tile_align_w=96`, `tile_align_h=32`. Matches the plan's "12 MB GMEM". Phoronix (headline only; page returned 403): "Adreno Gen 8 Vulkan merged for Mesa 26.0".
- Community A8xx driver builds (secondary sources, search snippets, not independently verified): whitebelyash `freedreno_turnip-CI tu_v26` (2026-05) lists Adreno 830 and warns **"GMEM rendering produces glitchy picture on A830 (write page faults), disable with `TU_DEBUG=sysmem`"**; StevenMXZ Turnip v27.0.0-R3 (2026-11-23) reported as the current A6xx/7xx/8xx single driver. **Risk for the plan:** the FBO strategy assumes GMEM/tiled mode on A830; budget a `TU_DEBUG=sysmem` fallback toggle in `turnip_loader`.
- The plan's SHA-256-pinned ZIP approach is compatible with adrenotools (`customDriverDir` must be app-private, not sdcard).

## 4. Minimal patch points (against edge @ 8f8d7a3c…)

| # | File(s) | Change | Est. LOC | Notes |
|---|---|---|---|---|
| P1 | `src/xenia/ui/vulkan/vulkan_instance.cc` (~L67-72) | use host-injected loader handle (`void*` from `adrenotools_open_libvulkan`) instead of `dlopen("libvulkan.so")` | ~10 | same code in Canary (54-59) |
| P2 | `src/xenia/base/memory_posix.cc` (`CreateFileMappingHandle`, Android branch ~L451) | accept fd from Rust memfd helper / call `memfd_create` (API 30+) | ~15 | |
| P3 | `src/xenia/base/memory.cc` or cvar default | `writable_executable_memory=false` on Android | ~3 | forces RW/RX dual view |
| P4 | `cpu/backend/a64/a64_code_cache.cc` `FlushCodeRange` | also flush RX alias in W^X mode | ~5 | |
| P5 | `cpu/backend/a64/a64_emitter.h` comments + test | forbid x18/w18; fix "x0-x18" comments | ~10 | |
| P6 | `src/xenia/base/platform_arm64.cc` | `getauxval` instead of xbyak `Cpu` (/sys probing) | ~8 | optional |
| P7 | `gpu/vulkan/vulkan_command_processor.cc:2668` | cvar `vulkan_mid_frame_submission_draws` (+ kMin/kEvery) | ~10 | Canary: ~60-100 |
| P8 | (proposed) new `apu/android/rust_audio_driver.{h,cc}` | `AudioDriver` (`Initialize/Shutdown/SubmitFrame(float*)/SetVolume`) → `extern "C"` Rust ring; register as `--apu=android` | ~120 | **Not in the patch queue.** The host implements this class itself (`host_audio.cc`), so no upstream change is needed. |
| P9 | config defaults (no code) | `shared_memory_zero_copy=false`, `enable_host_buffer=false`, `clock_no_scaling=true`, `clock_source_raw=true` (`inline_loadclock` per bench) | 0 | Turnip lacks external_memory_host |
| P10 | root `CMakeLists.txt` / new `cmake/android-ndk.cmake` | Android NDK toolchain wiring, `XE_PLATFORM_NAME`, link flags `-Wl,-z,max-page-size=16384`, skip `xenia-app`/wx | build-system | outside the C++ bridge budget; largest unknown |

Keep in C++ (do **not** move to Rust): `exception_handler_posix.cc` (already decodes ARM64 ESR; the Rust `exception_bridge` should wrap/install, not re-implement), `memory.cc` heap/16 KB logic, `code_cache_base.h`. Rust owns: loader handle + memfd fds + page-size queries (P1-P3), audio ring (consumed by the host's audio driver), ADPF, SAF. The proposed P1-P8 together are an estimated 180-200 LOC across files, each bridge file well under 200 LOC.

## 5. Risks / unverified / suggested follow-ups
1. No NDK r29 build attempted — no Android CMake path exists upstream (P10); a throw-away "compile `xenia-core`+cpu+gpu-vulkan for arm64-v8a" spike is the highest-value next step.
2. Android SELinux behaviour for RX/RW memfd/ASharedMemory views, x18/SCS, and Oryon `CNTFRQ_EL0` (19.2 MHz assumption) need a Fold 7 test.
3. Edge's fiber-based guest threads and fast-moving `edge` branch → pin SHA; budget monthly rebases; track `git log -- src/xenia/cpu/backend/a64 src/xenia/memory.cc src/xenia/gpu/vulkan`.
4. A830 GMEM glitch reports (community) → sysmem fallback.
5. libadrenotools is stale (2024-09) → vendoring and patching it is the audit's suggestion, and it is not done in this repository; verify its linker-namespace hooks on the target Android version.
6. Only 7 allocatable GPRs in the A64 allocator — expect register-pressure-bound performance; widening it is an upstream-diverging change.

## Appendix: key evidence
- Edge FSI removal `b27f2a935d23578dae2f8d793ab7cf1bc07aec0c` (2026-12-16); host RT growth `6565d883d36d0a5d4d4199087699e854c1fee29c`.
- Edge 16 KB: `7acf88d59f995e14f03094ae36f998a30aea4029`, `ca42e669c903a4808358730d1d2ef05f077d7911`, `bb106c546dab5644303537514e2f01c5ecf189ad`, `a415998b64dd615dcadb80b1dffc11f89f638151`. Canary: `acb215696f7b462d36393fc1f4f1fafeffd475e3`, CNTVCT raw clock `5b9c13b23fe77c1e185236449fb9cde0306e87e8`, VEC128 promotion revert `0e1307bd2e6bfeeff29635a6b823e72e61c97ce9`.
- Edge changes: debugger/savestates removal `349becab734708c5da2f29ee1da355eaedd4a36c`, fibers `b112994238bc255d04b28605ea1287686adf72de`.
- Mesa: MR URLs https://gitlab.freedesktop.org/mesa/mesa/-/merge_requests/{39874,44838,46551}; `src/freedreno/common/freedreno_devices.py` (a830 block), `src/freedreno/vulkan/tu_device.cc`, `tu_knl_kgsl.cc`.
- Canary branch `arm64` (HEAD `67cdaad18d464e744496835d064ff528f34e8b81`, 2026-03-25) is an early topic branch, superseded by `canary_experimental`; not recommended.
