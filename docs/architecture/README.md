# Xenia Fold 7 APK — Phase 1 Architecture Package

| Field | Value |
|---|---|
| Project | **Xenia Fold 7 APK** (Hybrid C++/Rust Xbox 360 Emulator for Samsung Galaxy Z Fold 7) |
| Phase / Gate | **Phase 1 Complete — Ready for Gate 2 (Human Approval)** |
| Date | 2026-12-20 |
| Author | Principal Systems Architect |
| Upstream Audit Status | **Incorporated** — `UPSTREAM-AUDIT.md` (Codebase Navigator, 2026-12-20) fully incorporated. |
| DevOps Feasibility Status | **Incorporated** — [devops-toolchain-check.md](devops-toolchain-check.md) (DevOps Engineer, 2026-12-20, live-verified on box) fully incorporated with zero pinning conflicts. |

---

## 1. Gate 2 Executive Summary

1. **Upstream Base (`ADR-0001`):** Base on **`has207/xenia-edge`** (branch `edge`, pinned commit `8f8d7a3c70a388715e58161fdddbc98f921d0b8a`) as a pinned fork + minimal patch queue (numbered patches listed in [`third_party/patches/xenia/README.md`](../../third_party/patches/xenia/README.md)). Because upstream lacks an Android CMake build and uses Boost.Context fibers, **M0's very first gate (M0.1)** is a fail-fast **NDK r29 `arm64-v8a` compile spike** of `xenia-core` + `cpu` + `gpu-vulkan`, with `xenia-canary @ 1abdb0bb` as fallback.
2. **Locked, Live-Verified Toolchain (`toolchain-matrix.md`, `ADR-0006`):**
   - **NDK r29 (`29.0.14206865`, Clang 21.0.0)** + **`minSdk = 35`**, `compileSdk = 36`, `targetSdk = 36` (zero API-36 native NDK symbols needed; avoids r29's CMake hard-fail on `android-36`; NDK r30 `30.0.16248370` documented as upgrade path).
   - **Rust `1.94.1` (LLVM 21.1.8)** + **`cargo-ndk 4.1.2`** (`-P 35`) so Cross-Language ThinLTO links cleanly with NDK r29 Clang 21 (avoiding Rust 1.100.1's LLVM 23 bitcode mismatch), with two distinct release profiles: `release-cross-lto` (primary) and `release-fat-fallback` (CI-tested fallback).
   - **AGP `9.5.3`** (explicit `ndkVersion = "29.0.14206865"`), **Gradle `9.9.4`**, **Temurin JDK `21.0.13.1+2`**, **SDK CMake `4.4.5`** (with `-DCMAKE_POLICY_VERSION_MINIMUM=3.5`; fallback `cmake;3.31.6`), provisioned under `/workspace/toolchains/`.
3. **Corrected Upstream Invariants (`ADR-0003`, `ADR-0004`):**
   - **ARM64 Registers:** `x19`=A64BackendContext, `x20`=PPCContext*, `x21`=membase, `x22–x28` allocatable; forbid `x18/w18` (P5 + Capstone test); guard inline `CNTVCT_EL0` 125/48 on `CNTFRQ_EL0 == 19.2 MHz`.
   - **Memory & W^X JIT:** Single **4.5 GiB sparse guest `memfd`** (P2); `writable_executable_memory = false` default on Android (P3); RW+RX I-cache flush (P4).
   - **Vulkan & Turnip A8xx:** Zero `DT_NEEDED libvulkan.so` (P1; the Rust runtime opens the system loader at run time, and `libadrenotools @ 8fae8ce` is not vendored, see [ADR-0011](adr/0011-emulator-host-and-vulkan-loader-baseline.md)); bundled SHA-256 Turnip A8xx ZIP (>= Mesa `901c006e`, MRs 39874/44838/46551) + user ZIP import; `shared_memory_zero_copy = false` / `enable_host_buffer = false` (P9); `vulkan_mid_frame_submission_draws` (P7); `TU_DEBUG=sysmem` toggle in `turnip_loader`.
4. **12-Crate Rust Runtime & Verification Without ADB (`ADR-0002`, `ADR-0005`, `ADR-0007`):** Acyclic 14-crate workspace (12 at Gate 1, two library-only crates added by ADR-0005 amendment 1), `< 200 LOC` C++ bridges, Miri on lock-free crates, DevOps-verified `apk_audit.py` + `repro_check.sh` + `apk_diff.py`; every on-device FPS/thermal/Turnip/SELinux/PGO claim that the root [`README.md`](../../README.md) section "Verified and unverified" does not list is marked **unverified on device**.

---

## 2. Package File Map

| Path | Description |
|---|---|
| [README.md](README.md) | This index & Gate 2 executive summary |
| [toolchain-matrix.md](toolchain-matrix.md) | Locked AGP 9.5.3, Gradle 9.9.4, JDK 21.0.13.1+2, NDK r29, Rust 1.94.1, CMake 4.4.5, `cargo-ndk 4.1.2`, flags & `/workspace/toolchains/` |
| [devops-toolchain-check.md](devops-toolchain-check.md) | DevOps Engineer's live box-feasibility & Cross-LTO / binary-audit verification report (read-only input) |
| [system-design.md](system-design.md) | 6-layer Mermaid diagram, boot/posture lifecycles, threading/lock hierarchy, 4.5 GiB `memfd` + W^X JIT memory map, failure modes |
| [adr/README.md](adr/README.md) | Index of MADR Architecture Decision Records [0001](adr/0001-upstream-base.md) to [0010](adr/0010-keystore-and-offline-security-posture.md); [ADR-0011](adr/0011-emulator-host-and-vulkan-loader-baseline.md) records the C++ emulator host and the Vulkan loader baseline; [ADR-0012](adr/0012-external-rust-crate-policy.md) is the external Rust crate policy |
| [perf-60fps.md](perf-60fps.md) | M5: one decision per Xbox 360 rule of the 60 FPS memory paper (implement, already upstream, or rejected), the APIs to build and the implementer split |
| [m4-verification.md](m4-verification.md) | Commands and measured results of the M4 build-host and Android-emulator verification; the single-title Galaxy Z Fold 7 observation is in the root [`README.md`](../../README.md) |
| [wolfram-derivations.md](wolfram-derivations.md) | Constants derived with Wolfram and where the code applies them |
| [contracts/README.md](contracts/README.md) | Index of FFI contracts for all 14 crates ([contracts/ffi/](contracts/ffi/README.md)), [telemetry_ring.md](contracts/telemetry_ring.md), and validated JSON/TOML schemas |
| [repo-layout.md](repo-layout.md) | Full monorepo directory tree & role ownership boundaries |
| [work-breakdown.md](work-breakdown.md) | Phase 2–3 work breakdown (M0.1 compile spike, M0.2–M6, sequential Phase 3 QA/Review/AppSec) |
| [AGENTS.md](AGENTS.md) | Ready-to-copy repo-root rules for Claude Fable (worktrees, CI gates, `< 200 LOC` cap, `unsafe` & honesty policy) |
| [risks-and-open-questions.md](risks-and-open-questions.md) | Prioritized technical/schedule/legal risks & crisp Gate 2 open questions |

---

## 3. Gate 2 Sign-Off Checklist

- [ ] Approve `has207/xenia-edge @ 8f8d7a3c` + M0.1 NDK r29 compile-spike fail-fast gate (`G2-1`).
- [ ] Approve prebuilt SHA-256-pinned Turnip A8xx ZIP strategy for M0/M3 (`G2-2`).
- [ ] Approve provisional per-game profile strategy (`G2-3`).
- [ ] Accept Android SDK licenses (`sdkmanager --licenses`) & authorize DevOps M0 provisioning under `/workspace/toolchains/` + Claude Fable dispatch on `fable/m0-scaffold`.
