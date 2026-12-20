# Risks & Open Questions (Gate 2)

> **Settled Gate 1 Decisions (NOT re-asked here):** No physical Fold 7 over ADB; bundle one pinned SHA-256 Turnip A8xx build + allow user ZIP import; all 12 Rust crates; `< 200 LOC` C++ bridges; no `INTERNET` permission in v1; local dev/RC keystore + Gate 4 user keystore; adaptive pipeline cache cap `min(4 GiB, free - 2 GiB)`; crypto project paused.

---

## 1. Prioritized Technical, Schedule & Legal Risks

| ID | Risk | Severity | Mitigation | Owner |
|---|---|---|---|---|
| **R-1** | **Stale 2022 Android build / absent upstream Android CMake (Patch P10).** `has207/xenia-edge` has no working Android CMake path; C++20/NDK r29 build breaks could stall M0. | **High** | **M0.1 First Gate:** Run an NDK r29 `arm64-v8a` compile spike (`xenia-core` + `cpu` + `gpu-vulkan`) before scaffolding M0. Keep `xenia-canary @ 1abdb0bb` as documented fallback (`ADR-0001`). | DevOps / Backend |
| **R-2** | **`xenia-edge` Boost.Context AAPCS64 fiber threading on Android (`b11299423`).** Edge runs all guest threads on Boost.Context fibers; AAPCS64 assembly + Android ShadowCallStack (`x18`) interaction is unverified on Android. | **High** | Verify Boost.Context fiber compilation in M0.1 spike; forbid `x18/w18` in A64 emitter via Patch P5 + Capstone test; keep host fiber smoke test in M2; flag runtime behavior as unverified on device until user sideload. | Backend |
| **R-3** | **Android SELinux W^X denials & 39-bit VA guest alias headroom.** Dual-mapped RW/RX `memfd` or `1<<n` guest views (`n <= 38`) could fail on Android 16 / One UI 8. | **High** | Patch P3 defaults `writable_executable_memory = false`; edge provides OS-chosen JIT VA fallback; return structured `JitWxMappingDenied(errno)` (`EC-3`) with diagnostic bundle export. | Backend / Architect |
| **R-4** | **Adreno 830 GMEM write-page-fault visual glitches & stale `libadrenotools` (`8fae8ce`, 2024-09).** Community Turnip A830 reports GMEM corruption; `liblinkernsbypass` hooks bionic `dlopen` on Android 16. | **High** | Expose `TU_DEBUG=sysmem` fallback toggle in `turnip_loader` & Driver Manager UI; vendor `libadrenotools` under `third_party/` for patching; auto-rollback on init failure (`ADR-0004`). | Backend / Frontend |
| **R-5** | **No physical Fold 7 over ADB in Phases 2–3.** Live 30 FPS, 38–43 °C thermal calibration, Oryon `CNTFRQ_EL0 == 19.2 MHz`, BT reconnect, and PGO gains cannot be measured before user sideload. | **Med** | Enforce `ADR-0007` & `AGENTS.md §7` honesty contract; maximize host/Miri/Capstone/ELF/determinism verification; keep PGO ingest pipeline ready; ship rich Diagnostic Bundle Export (`FR-TEL-5`). | QA / Eng. Director |
| **R-6** | **Box RAM ceiling (15 GiB, 0 swap) & no Docker/Podman installed.** Linking Xenia Core + LTO concurrently could OOM; container builds cannot be tested locally without Docker/Podman approval. | **Med** | Cap Ninja/Cargo link jobs (`-j4`) in `ci-local.sh`; provision pinned native toolchain under `/workspace/toolchains/` (proven in `devops-toolchain-check.md`) and mirror pins in `Dockerfile.build`. | DevOps |
| **R-9** | **CMake 4.4.5 submodule compatibility & Rust 1.94.1 pin age (~8 mo behind stable).** Older Xenia submodules may declare `cmake_minimum_required < 3.5`; Rust 1.94.1 is pinned for LLVM 21 Cross-LTO with NDK r29. | **Low–Med** | Pass `-DCMAKE_POLICY_VERSION_MINIMUM=3.5` (fallback to SDK `cmake;3.31.6` if M0.1 fails); keep `release-fat-fallback` green in CI so upgrading Rust never blocks releases (`ADR-0006`). | DevOps / Architect |
| **R-7** | **Register pressure in A64 allocator (only 7 allocatable GPRs, `x22–x28`).** Limits peak CPU emulation throughput on heavy titles. | **Med** | Do NOT rewrite the allocator in v1 (too divergent from upstream); rely on edge's VEC128 context promotion, LSE atomics, inline `CNTVCT_EL0`, and future device-collected PGO. | Backend / Data & AI |
| **R-8** | **Legal / license compliance.** Bundling Mesa Turnip (MIT) + Xenia (BSD-3) + `libadrenotools` + Oboe; zero copyrighted ROMs/keys. | **Low–Med** | Enforce `NG-2` (synthetic test fixtures only), ship `THIRD_PARTY_NOTICES.md` + in-app Notices screen, include neutral README legal disclaimer (`OQ-9`). | AppSec / Tech Writer |

---

## 2. Genuine Open Questions for Gate 2 (Human Sign-Off)

Only three genuine decisions remain for Gate 2 (all Gate 1 defaults are already treated as settled):

| # | Question | Options | Recommended Default |
|---|---|---|---|
| **G2-1** | **Approve `has207/xenia-edge` (`8f8d7a3c`) + M0.1 compile-spike gate?** (Carries a minimal patch queue P1–P10 and accepts edge's fiber threading & no upstream PR path, with `xenia-canary @ 1abdb0bb` as fallback if M0.1 fails.) | (a) Approve `xenia-edge` + M0.1 gate; (b) Force `xenia-canary` from M0 | **(a) `xenia-edge` + M0.1 fail-fast compile spike** (`ADR-0001`). |
| **G2-2** | **Bundled Turnip A8xx artifact source for M0/M3:** Should DevOps/Backend build Turnip A8xx from Mesa source (>= `901c006e`) inside the build container, or pin a specific prebuilt community release ZIP + SHA-256 (e.g. Mesa 26.3.2+ / Turnip v27+) once verified? | (a) Pin & SHA-256-verify a known-good prebuilt Turnip A8xx ZIP in M0/M3; (b) Build Mesa Turnip from source in CI container | **(a) Pin a verified prebuilt Turnip A8xx ZIP (with Mesa commit >= `901c006e` & MRs 39874/44838/46551)** to keep M0 container build times fast; optionally add from-source Mesa recipe in Phase 4. |
| **G2-3** | **Exact Title IDs for Forza, Gears, Crysis, and Halo Reach per-game profiles (`OQ-14`):** Confirm shipping `544307D5` (Ninja Gaiden 2) and `4D5307F1` (Fable II) as concrete provisional profiles in M6, with the remaining four titles as clearly marked `provisional = true` templates until you supply your exact game variants? | (a) Ship concrete provisional profiles for NG2 & Fable II + templates for the other four; (b) Supply exact Title IDs now | **(a) Ship provisional profiles & templates now**; easy one-file update whenever you provide your Title IDs. |
