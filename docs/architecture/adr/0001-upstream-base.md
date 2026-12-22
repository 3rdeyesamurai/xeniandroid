# ADR-0001: Upstream Xenia Base Selection

- **Status:** Proposed (Gate 2). The upstream tree is compiled from a patched checkout named by `-PxeniaUpstreamDir` (not vendored). `third_party/patches/xenia/README.md` lists the patch queue and is authoritative.
- **Date:** 2026-12-20
- **Inputs:** `UPSTREAM-AUDIT.md` (Codebase Navigator, 2026-12-20), `PRD.md` v0.1, `FIRM-EXECUTION-PLAN.md`

## Context
We must select an upstream C++ Xenia core base for our Galaxy Z Fold 7 (`arm64-v8a`, Adreno 830; the phone the build was run on reports 4 KiB kernel pages, and the design also covers 16 KiB kernels) emulator. Two candidates were audited by Codebase Navigator:
1. `xenia-canary/xenia-canary` (branch `canary_experimental`, HEAD `1abdb0bbe12fca29a9af2695385fdea91964d6cd`)
2. `has207/xenia-edge` (branch `edge`, HEAD `8f8d7a3c70a388715e58161fdddbc98f921d0b8a`)

Codebase Navigator verified in source code that:
- **16 KiB host pages:** `xenia-edge` implements full 16 KiB host-page commit/protect and 4 KiB user-mode translation tables (`7acf88d59`, `ca42e669c`, `bb106c546`, `a415998b6`) and conditional `NeedsPhysicalRemap()` for the `0xE0000000` alias. `xenia-canary` still has `ShouldSkipHostCommit() -> true` when `page_size() > 0x1000` (silently dropping guest protections on 16 KiB kernels).
- **A64Backend maturity:** `xenia-edge` has 32 non-merge A64 commits since 2026-10-01 vs 4 in Canary, adding LSE atomics, inline `CNTVCT_EL0` clock reads, VEC128 context promotion, `DeadCRStoreEliminationPass`, and encoded rel32 call indirection with an OS-chosen VA fallback when fixed `0x80000000/0xA0000000` is unavailable.
- **Vulkan:** `xenia-edge` is FBO-only (FSI removed `b27f2a935`), enables `VK_KHR_dynamic_rendering` by default, and already implements draw-count-bounded mid-frame submission (`EndSubmissionIfGpuStarved()`).
- **Risks of `xenia-edge`:** High commit churn, single-maintainer fork that rejects drive-by PRs, no working Android CMake build (stale 2022 Android assumptions), and Boost.Context AAPCS64 fiber-based guest threading (`b11299423`) not yet verified on Android NDK r29.

## Decision
1. **Base on `has207/xenia-edge`, branch `edge`, pinned to commit `8f8d7a3c70a388715e58161fdddbc98f921d0b8a`**, carried as a pinned fork/submodule at `third_party/xenia/` with a numbered minimal patch queue at `third_party/patches/xenia/` (the queue is listed in that directory's `README.md`).
2. **Adopt upstream's ARM64 register map** (`x19 = A64BackendContext`, `x20 = PPCContext*`, `x21 = membase`, `x22–x28` allocatable) rather than rewriting the register allocator.
3. **Link core static libraries only** (`xenia-core`, `xenia-cpu`, `xenia-gpu-vulkan`, `xenia-kernel`, `xenia-apu`) and skip `xenia-app`/wxWidgets (Patch P10).
4. **Gate M0 on an NDK r29 `arm64-v8a` compile spike (M0.1):** Compile `xenia-core` + `cpu` + `gpu-vulkan` + Boost.Context fibers under NDK r29 before scaffolding the rest of M0.
5. **Documented fallback:** Keep `xenia-canary/canary_experimental @ 1abdb0bbe12fca29a9af2695385fdea91964d6cd` as the fallback base if M0.1 hits an unresolvable NDK r29 / fiber blocker.

## Consequences
- **Positive:** Eliminates months of 16 KiB memory-subsystem, LSE, dynamic-rendering, and OS-chosen JIT VA fallback engineering. Keeps the upstream patch queue minimal (see `third_party/patches/xenia/README.md`), including the P10 CMake wiring.
- **Negative:** Upstreaming Android patches is not feasible; we own periodic scheduled rebases (monthly cadence) and must validate Boost.Context fibers on Android.
- **Neutral:** Debugger/savestates were removed in `xenia-edge` (`349becab7`); neither is a v1 PRD requirement.

## Alternatives Considered
- **`xenia-canary` (`canary_experimental`):** Lower churn and org-maintained, but requires backporting 16 KiB host-page commit, OS-chosen JIT VA fallback, LSE atomics, dynamic rendering, and mid-frame submission (~hundreds of invasive LOC). Retained as fallback.
- **`xenia-canary` (`arm64` branch):** Superseded early topic branch (2026-03-25); rejected.

## Verification
- **M0.1 Compile Spike:** NDK r29 `arm64-v8a` static libs build cleanly with zero SVE and 16 KiB ELF segment alignment (which also loads on 4 KiB kernels).
- **Patch Minimality:** Code Reviewer verifies all upstream diffs live exclusively in `third_party/patches/xenia/` (`NFR-17`).
