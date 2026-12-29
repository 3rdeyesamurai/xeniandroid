# AGENTS.md — Xenia Fold 7 APK

> **Canonical Implementation Rules for Claude Fable and Firm Specialists.**
> Copy this file verbatim to the repository root in M0. Every rule here is enforced by `scripts/ci/ci-local.sh` and independent Phase 3 review.

---

## 1. Project Identity & Non-Negotiable Invariants

- **Target:** Samsung Galaxy Z Fold 7 (`arm64-v8a` only, Snapdragon 8 Elite / Oryon Gen 2, Adreno 830; the test phone's kernel uses 4 KiB pages, and the build is 16 KiB aligned so it loads on either).
- **Locked Toolchain (`toolchain-matrix.md`, `ADR-0006`):** NDK r29 (`29.0.14206865`, Clang 21.0.0), `minSdk = 35` / `compileSdk = 36` / `targetSdk = 36`, AGP `9.5.3` (explicit `ndkVersion`), Gradle `9.9.4`, Temurin JDK `21.0.13.1+2`, SDK CMake `4.4.5` (`-DCMAKE_POLICY_VERSION_MINIMUM=3.5`; fallback `3.31.6`), Rust `1.94.1` (LLVM 21.1.8) + `cargo-ndk 4.1.2` (`-P 35`), provisioned under `/workspace/toolchains/`. Always pass `-ffile-prefix-map` (C/C++) and `--remap-path-prefix` (Rust) for reproducible unsigned APKs.
- **Upstream Base (`ADR-0001`):** `has207/xenia-edge`, branch `edge`, pinned commit `8f8d7a3c70a388715e58161fdddbc98f921d0b8a` with minimal patch queue (`third_party/patches/xenia/`; its `README.md` lists the patches). The upstream tree is fetched and patched at build time, not vendored. **M0 First Gate:** NDK r29 `arm64-v8a` compile spike of `xenia-core` + `cpu` + `gpu-vulkan` MUST pass before full M0 scaffold.
- **ARM64 Register & Clock Invariants:** Adopt upstream register assignment (`x19`=A64BackendContext, `x20`=PPCContext*, `x21`=membase, `x22–x28` allocatable); **forbid `x18/w18`** (ShadowCallStack). Guard inline `CNTVCT_EL0` 125/48 clock ratio on `CNTFRQ_EL0 == 19.2 MHz`.
- **Zero Copyrighted Content (`NG-2`):** Never commit game ROMs, ISOs, GOD packages, XEX files, console keys, BIOS/NAND dumps, or copyrighted cover art. All test fixtures must be synthetic.
- **Zero SVE / SVE2 (`NG-3`, `GATE-C5`):** Oryon Gen 2 does not implement SVE/SVE2. All Rust, C++, linked third-party binaries, and emitted JIT code must contain **zero** SVE/SVE2 instructions (verified by `llvm-objdump` + Capstone JIT test).
- **Zero Direct `libvulkan.so` Linkage (`NG-5`, `GATE-C6`):** Always compile with `VK_NO_PROTOTYPES=1`. No shipped `.so` may list `libvulkan.so` in `DT_NEEDED`. Vulkan is opened at run time by the Rust runtime (`dlopen("libvulkan.so")` for the system loader, or the libadrenotools-hooked loader through `turnip_loader`) and handed to the core by Patch P1 (`xe_vulkan_get_injected_handle()`) (`ADR-0011`). libadrenotools is vendored and patched in `third_party/libadrenotools/` (three `.so` files nothing links) and is `dlopen`ed only for a selected custom driver (`ADR-0013`). Disable `shared_memory_zero_copy` & `enable_host_buffer` for Turnip bring-up (P9).
- **Zero Java/Kotlin `AudioTrack` (`NG-4`, `GATE-C9`):** All audio output goes through native AAudio in `audio_pipeline`, fed by the host's `RustAudioDriver` (`emulator-core/src/main/cpp/host/host_audio.cc`; no upstream patch).
- **Zero `INTERNET` & Zero `MANAGE_EXTERNAL_STORAGE` (`NFR-14`, `FR-LIB-5`):** Merged `AndroidManifest.xml` must not declare either permission.
- **16 KiB Page-Size Agnostic (`NG-6`, `GATE-C4`):** Never hardcode `4096` or `0x1000` for host allocation, protection, guard pages, or write-watch stride. Always use `page_size::host_page_size()`. The **only** permitted `0x1000` constant is the conditional `0xE0000000` guest physical-remap emitter offset (`NeedsPhysicalRemap()`, `ADR-0003`), tagged with `// ALLOW_4KB_GUEST_OFFSET: ADR-0003`.
- **Strict W^X (`EC-3`):** Never create a `PROT_READ | PROT_WRITE | PROT_EXEC` mapping. Patch P3 sets `writable_executable_memory = false` by default on Android; JIT uses dual-mapped RW/RX `memfd` aliases + `FlushCodeRange` on both RW and RX (P4). Guest RAM uses a single 4.5 GiB sparse `memfd` (P2).

---

## 2. Git Branch & Worktree Conventions

- **Never commit directly to `main`.**
- **Claude Fable worktrees:** `fable/<milestone>-<slug>` (e.g., `fable/m0-scaffold`, `fable/m1-rust-runtime`, `fable/m2-memory-jit`).
- **Architecture / Contract changes:** `arch/contract-<slug>` (Principal Systems Architect only).
- **Specialist fixes / CI / Docs:** `ops/<slug>`, `qa/<slug>`, `sec/<slug>`, `docs/<slug>`.
- **One bounded milestone per worktree.** Do not touch files outside your assigned milestone's ownership boundary.

---

## 3. Contract-First Rule

- The FFI signatures in `docs/architecture/contracts/ffi/` and JSON schemas in `contracts/` are authoritative.
- If implementation reveals a gap in an FFI signature, error code, or schema, **stop and report it to Engineering Director** so Principal Systems Architect can update the contract on an `arch/contract-<slug>` branch. Never silently diverge from the contract.

---

## 4. Code Organization & C++ Bridge Hard Cap (`GATE-C7`)

- **Rust workspace:** Exactly the 14 approved crates under `emulator-core/src/main/rust/crates/`:
  `xenia-android-runtime`, `adpf_governor`, `audio_pipeline`, `saf_vfs`, `turnip_loader`, `page_size`, `exception_bridge`, `writewatch_tracker`, `pipeline_cache_store`, `xex_iso_reader`, `input_mapper`, `telemetry_ring`, `gpu_mem_pool`, `xenos_texture`.
  `gpu_mem_pool` and `xenos_texture` are library-only: they use `#![forbid(unsafe_code)]`, export no FFI, and `xenia-android-runtime` does not depend on them. Their only allowed workspace edge is `gpu_mem_pool -> page_size` (`ADR-0005` amendment 1). Do not add new crates or introduce cyclic dependencies (`ADR-0005`).
- **External crates (`ADR-0012`):** Use only the external crates `ADR-0012` allows, only in the crate it names, pinned `=x.y.z` and locked in `Cargo.lock` (`--locked`). A crate that builds or links C, C++ or assembly needs an ADR amendment. `libvulkan.so` is opened only at run time with `dlopen` (the system loader, or the libadrenotools-hooked loader) and is never a `DT_NEEDED` entry (`GATE-C6`); `ash` only with `features = ["loaded"]` and the injected handle. `assert_no_alloc` is allowed only as a dev-dependency behind the `alloc_guard` feature. `cargo audit` must be clean (`GATE-C11`).
- **C++ bridge cap:** Every file under `emulator-core/src/main/cpp/bridges/` MUST be **strictly `< 200` lines** (CI enforces `wc -l < 200`). No business logic, state machines, ZIP parsing, or thermal math in C++ bridges — keep that in Rust.
- **Upstream Xenia minimality (`NFR-17`):** Keep all changes to the upstream Xenia tree as minimal, numbered patch files in `third_party/patches/xenia/` (the `README.md` there lists them). Keep `exception_handler_posix.cc`, `memory.cc`, and `code_cache_base.h` in C++. Never hardcode developer machine paths.
- **Layering:** Kotlin app → JNI bridges (`bridges/`) → Rust runtime (`xe_rt_*` facade) → C ABI `xe_host_*` (`include/xenia_host.h`) → C++ emulator host (`emulator-core/src/main/cpp/host/`) → patched Xenia core. Without an upstream tree the host is `host_stub.cc` and every host call returns `XE_STATUS_CORE_NOT_LINKED`. `XE_STATUS` and `XeHostState` values are part of the C ABI: never renumber them.
- **Batched FFI (`NG-10`):** Zero per-instruction or per-draw-call FFI crossings.

---

## 5. Rust `unsafe` & Concurrency Policy (`GATE-C3`, `GATE-C8`)

- Every crate root MUST include:
  ```rust
  #![deny(unsafe_op_in_unsafe_fn)]
  #![warn(clippy::all, clippy::pedantic)]
  ```
- Every `unsafe { ... }` block MUST be immediately preceded by a single-line `// SAFETY: <invariant>` comment explaining why the operation cannot cause UB.
- **Containment:** `unsafe` is forbidden in `adpf_governor`, `input_mapper`, and `xex_iso_reader` (use `#![forbid(unsafe_code)]`). Minimize `unsafe` in `exception_bridge` to the async-signal-safe `SIGSEGV` wrapper only.
- **Miri requirement:** All pure-Rust lock-free data structures (`audio_pipeline` SPSC ring, `telemetry_ring`, `writewatch_tracker` bitmap, `pipeline_cache_store` LRU index) MUST have `cargo miri test` coverage that passes with zero UB. The same applies to `gpu_mem_pool` (texture cache and slab index) and to `page_size` (`GuestMemoryArena` chunk reads and writes). Tests that call `mmap`/`madvise` are marked `#[cfg_attr(miri, ignore)]`.
- **Real-time & signal safety:** Zero heap allocations, zero locks, and zero logging inside the AAudio callback and `SIGSEGV` handler.
- **Panic-free FFI (`RK-12`):** Release builds use `panic = "abort"`. Never allow untrusted input, arithmetic overflow, or missing keys to panic across FFI; validate and return typed error codes.

---

## 6. Mandatory Local CI Gate Before Every Handoff

Before handing off any worktree, run:
```bash
./scripts/ci/ci-local.sh
```
Every check must exit 0:
1. `GATE-C1`: Clean `./gradlew assembleDebug` (and `assembleRelease` for M6).
2. `GATE-C2`: `cargo clippy --workspace --all-targets -- -D warnings` & `cargo fmt --check`.
3. `GATE-C3`: `cargo miri test` on lock-free crates.
4. `GATE-C4`: `scripts/ci/check-elf-16kb.sh` (`apk_audit.py` `CHECKS=C4,APK`) confirms every `PT_LOAD` alignment is a multiple of `0x4000` and `p_offset ≡ p_vaddr (mod p_align)` (with `useLegacyPackaging=true`, `.so` entries are deflated so `zipalign -c -P 16` reports `OK - compressed` and ELF `PT_LOAD` is binding).
5. `GATE-C5`: `scripts/ci/check-zero-sve.sh` (`apk_audit.py` `CHECKS=C5`, NDK `llvm-objdump -d --no-show-raw-insn --mattr=+all`) confirms zero SVE/SVE2/SME and zero undecodable words + Capstone JIT test confirms zero SVE and zero `x18/w18`.
6. `GATE-C6`: `scripts/ci/check-no-libvulkan.sh` (`apk_audit.py` `CHECKS=C6`) confirms zero `libvulkan.so` in `DT_NEEDED`.
7. `GATE-C7`: Every C++ bridge file `< 200 LOC`.
8. `GATE-C8`: `#![deny(unsafe_op_in_unsafe_fn)]` + `// SAFETY:` on every `unsafe` block.
9. `GATE-C9`: Zero `AudioTrack` references in APK classes.
10. `NFR-14` / `FR-LIB-5`: Zero `INTERNET` and zero `MANAGE_EXTERNAL_STORAGE` in merged manifest.
11. `GATE-C11`: `cargo-audit` and `gitleaks` clean.
12. `GATE-C10` (M6/release): `scripts/ci/repro_check.sh` confirms byte-identical unsigned release APK across two clean clones in different paths (`apk_diff.py` diagnoses any delta).

---

## 7. Honesty Rule (Device Claims)

- **Never fabricate or imply on-device measurements.** Report as observed on a Galaxy Z Fold 7 only what the root `README.md` section "Verified and unverified" lists. Everything else, including on-device FPS and 1% lows beyond that observation, 38–43 °C thermal cliff calibration, live Adreno 830 Turnip rendering (GMEM vs `TU_DEBUG=sysmem`), Oryon `CNTFRQ_EL0` verification, 39-bit VA guest alias headroom, SELinux AVC absence, Bluetooth audio reconnect, and PGO speedups MUST be reported as **unverified on device**.
- Report only what was actually executed and observed (host unit tests, Miri, Capstone JIT checks, ELF/objdump/readelf scans, deterministic APK build hashes).
