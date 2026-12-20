# ADR-0006: Cross-LTO, PGO Pipeline & Zero-SVE Codegen

- **Status:** Proposed (Gate 2)
- **Date:** 2026-12-20
- **Inputs:** Gate 1 Decision #1, `PRD.md` v0.1 (`NG-3`, `GATE-C5`, `GATE-C12`, `RK-5`), `UPSTREAM-AUDIT.md` (§3.1), `devops-toolchain-check.md` (§0, §2.4)

## Context
Snapdragon 8 Elite (Oryon Gen 2) implements ARMv8.7-A with CRC, DotProd, FP16, and LSE atomics, but **no SVE/SVE2**. Meanwhile, DevOps's live box verification (`devops-toolchain-check.md §2.4`) proved two critical compiler/linker constraints:
1. **LLVM Major Alignment Required for Cross-LTO:** NDK r29 (`29.0.14206865`) ships **Clang/LLVM 21.0.0**. Current stable Rust (`1.100.1`, LLVM `23.1.5`) fails Cross-Language ThinLTO with `ld.lld: error: Invalid summary version 14. Version should be in the range [1-12]`. Pinning **Rust `1.94.1` (LLVM `21.1.8`)** aligns LLVM major 21, links cleanly with NDK r29 (and r30), and inlines across the C/Rust boundary.
2. **Mutual Exclusivity of `lto = "fat"` and `-C linker-plugin-lto`:** With `-C linker-plugin-lto`, `rustc` emits LLVM bitcode and `clang/lld` runs ThinLTO at final link; Rust's own `lto = "fat"` does not run in that build. Therefore a single Cargo profile cannot satisfy both.

## Decision
1. **Pin Rust `1.94.1` (LLVM `21.1.8`) with NDK r29 (`29.0.14206865`, Clang `21.0.0`):**
   - Lock `channel = "1.94.1"` in `rust-toolchain.toml` (components `clippy`, `rustfmt`, `llvm-tools`; target `aarch64-linux-android`), plus a separate dated nightly pin for `cargo miri test` (`GATE-C3`).
2. **Two Distinct Release Cargo Profiles:**
   - **`release-cross-lto` (Primary):** `lto = "thin"` + `-C linker-plugin-lto -C embed-bitcode=yes` on Rust, linked with `-flto=thin -fuse-ld=lld` on C/C++ compile and link lines to inline hot FFI seams (`on_frame_presented`, `writewatch_tracker`, `audio_pipeline`).
   - **`release-fat-fallback` (Fallback — always kept green in CI):** `lto = "fat"`, `codegen-units = 1`, `panic = "abort"` inside the Rust staticlib linked across the batched `#[repr(C)]` C ABI without cross-LTO. If a future toolchain bump ever breaks bitcode compatibility, release builds switch immediately to `release-fat-fallback`.
3. **Strict Zero-SVE Target Flags & Dual Verification:**
   - **Rust:** `-C target-feature=+crc,+dotprod,+fp16,+lse,-sve,-sve2 --remap-path-prefix=$PWD=/src`.
   - **C/C++ (NDK r29 Clang 21):** `-march=armv8.7-a+crc+dotprod+fp16+lse -ffile-prefix-map=${CMAKE_SOURCE_DIR}=/src` (live-verified on NDK r29; no armv8.x base enables SVE).
   - **Dual Verification:** Static `scripts/ci/apk_audit.py` (`CHECKS=C5`, using NDK `llvm-objdump -d --no-show-raw-insn --mattr=+all`) over all shipped `.so` binaries **plus** a Capstone unit test over emitted A64 JIT blocks verifying zero SVE/SVE2 and zero `x18/w18`.
4. **PGO Profile-Ingest Pipeline (Ready Without Device Claims):**
   - Provide `scripts/pgo/ingest-profdata.sh` and Gradle property `-PxeniaPgoProfdata=<dir>`. Because Rust (`LLVM 21.1.8`) and NDK C++ (`LLVM 21.0.0`) use distinct `llvm-profdata` binaries, keep Rust and C++ `.profraw`/`.profdata` sets separate (Rust uses rustup `llvm-tools`; C++ uses NDK `llvm-profdata`).
   - Until real Fold 7 traces are supplied by the user, Phase 2–3 release APKs build without PGO and mark PGO gains **unverified on device** (`ADR-0007`).

## Consequences
- **Positive:** Real cross-language ThinLTO proven buildable on this box today; clean, CI-tested `release-fat-fallback` prevents toolchain lock-in; zero SVE guaranteed on static and JIT code; deterministic build paths via prefix-mapping.
- **Negative:** Rust `1.94.1` is ~8 months behind latest stable (`1.100.1`); crates must support MSRV 1.94.1, and any security bump stays within LLVM-21-compatible Rust or switches to `release-fat-fallback`.

## Alternatives Considered
- **Latest stable Rust (`1.100.1`) without Cross-LTO:** Viable fallback (DevOps Option D), but gives up verified Cross-LTO inlining across hot FFI seams.
- **Single profile combining `lto = "fat"` and `-C linker-plugin-lto`:** Invalid — proven by DevOps that `rustc` leaves archive members as bitcode and ignores fat LTO.

## Verification
- `GATE-C5` (`apk_audit.py` `CHECKS=C5`) + Capstone JIT test; CI builds both `release-cross-lto` and `release-fat-fallback` in M6; `ingest-profdata.sh` tested on synthetic host fixtures without shipping synthetic profiles in the RC APK.
