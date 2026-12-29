# ADR-0007: Host & CI Verification Model

- **Status:** Proposed (Gate 2)
- **Date:** 2026-12-20
- **Inputs:** Gate 1 Decision #1, `PRD.md` v0.1 (§8, `RK-2`), `UPSTREAM-AUDIT.md` (§5), `devops-toolchain-check.md` (§3)

## Context
At Gate 1, the human approved building and verifying Phases 2–3 with host and CI checks that need no connected Samsung Galaxy Z Fold 7. The DevOps Engineer implemented and tested the exact host/CI audit scripts (`apk_audit.py`, `repro_check.sh`, `apk_diff.py`) against positive and negative controls. This ADR covers what host and CI prove.

## Decision
Establish a two-column **Verification Contract** enforced across M0–M6, QA Evaluator reports, and Gate 3/4 release notes:

### 1. Deterministically Proven in Host & CI (Must Be 100% Green)
- **Build & Reproducible Unsigned APK (`GATE-C1`, `GATE-C10`):** Clean `./gradlew assembleDebug assembleRelease` using `/workspace/toolchains/` (or matching container), plus `scripts/ci/repro_check.sh` (two clean clones in different paths with `SOURCE_DATE_EPOCH`, `-ffile-prefix-map`, and `--remap-path-prefix` producing byte-identical unsigned APKs; `scripts/ci/apk_diff.py` diagnoses any delta). Split DWARF archived before strip.
- **Rust Quality & Memory Safety (`GATE-C2`, `GATE-C3`, `GATE-C8`):** Zero clippy warnings, `cargo fmt --check`, `cargo miri test` (dated nightly pin) passing on all lock-free structures (`audio_pipeline` SPSC, `telemetry_ring`, `writewatch_tracker` bitmap, `pipeline_cache_store` LRU), `#![deny(unsafe_op_in_unsafe_fn)]` + `// SAFETY:` check.
- **Binary & Packaging Audits via `scripts/ci/apk_audit.py` (`GATE-C4`, `GATE-C5`, `GATE-C6`, `GATE-C9`):**
  Thin per-gate wrapper scripts delegate to the single tested `scripts/ci/apk_audit.py`:
  - `check-elf-16kb.sh` (`CHECKS=C4,APK`): Parses `Elf64_Phdr` directly (`e_machine == 183`, every `PT_LOAD p_align` a multiple of `0x4000`, and `p_offset ≡ p_vaddr (mod p_align)`). Note: with `useLegacyPackaging = true`, `.so` entries inside the APK are DEFLATED so `zipalign -c -P 16 -v 4` reports `OK - compressed` and **ELF `PT_LOAD 0x4000` is the binding 16 KiB check**.
  - `check-zero-sve.sh` (`CHECKS=C5`): NDK `llvm-objdump -d --no-show-raw-insn --mattr=+all` scanning mnemonics/operands (symbol/comment-stripped) for zero SVE/SVE2/SME and zero undecodable words **plus** Capstone JIT unit test proving zero SVE and zero `x18/w18`.
  - `check-no-libvulkan.sh` (`CHECKS=C6`): `llvm-readelf -d` confirming zero `libvulkan.so` in `DT_NEEDED`.
  - `check-no-audiotrack.sh` (`GATE-C9`) & `check-no-internet-perm.sh` (`NFR-14`/`FR-LIB-5`): Zero `AudioTrack`, zero `INTERNET`, zero `MANAGE_EXTERNAL_STORAGE`.
- **Architecture & Security (`GATE-C7`, `GATE-C11`):** Every C++ bridge file `< 200 LOC`; zero hardcoded `4096/0x1000` outside allowlisted emitter offset; `cargo-audit` and `gitleaks` clean; host unit/fault-injection tests.

### 2. Explicitly Marked "Unverified on Device"
Host and CI cannot prove these. Nothing below is covered by the host and CI checks.
- Sustained frame rate and 1% lows across titles (`NFR-1`); one title was observed in one scene, which is not a benchmark.
- Fold 7 skin-temperature calibration of ADPF Tier 1 / Tier 2 thresholds (`FR-THM-4`).
- Custom-driver (Turnip) rendering, GMEM vs `TU_DEBUG=sysmem` visual behavior, and linker-namespace loading of the bundled Turnip package (`libadrenotools` is not in the tree; ADR-0011).
- Any title other than the one run, save and load, and sessions longer than about 40 minutes.
- Android SELinux AVC behavior for dual-mapped RW/RX `memfd` JIT, 39-bit VA guest alias headroom, and the Oryon `CNTFRQ_EL0` (19.2 MHz) check, as separate checks.
- Bluetooth / wired audio route-change latency and audio quality, physical hinge posture transitions, any measurement on battery power, and real-world PGO speedups.

## Verification
- Enforced by `scripts/ci/ci-local.sh`, QA Evaluator's Phase 3 Verification Matrix, and `AGENTS.md §7`.
