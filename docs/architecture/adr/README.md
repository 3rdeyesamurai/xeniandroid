# Architecture Decision Records (ADRs)

All decisions follow MADR format (Context, Decision, Consequences, Alternatives, Verification) and incorporate **Gate 1 approvals** and Codebase Navigator's `UPSTREAM-AUDIT.md` (2026-12-20).

| ADR | Title | Status | Key Decision |
|---|---|---|---|
| [ADR-0001](0001-upstream-base.md) | Upstream Xenia Base Selection | Proposed (Gate 2) | Base on `has207/xenia-edge` (`edge` @ `8f8d7a3c`) as pinned fork + patch queue P1–P10; keep `xenia-canary` (`1abdb0bb`) as documented fallback |
| [ADR-0002](0002-ffi-boundary-cxx-vs-c-abi.md) | FFI Boundary: `cxx` vs `#[repr(C)]` C ABI | Proposed (Gate 2) | `cxx::bridge` for control/config/SAF/driver lifecycle; batched `#[repr(C)]` for hot paths (frame present, audio CB, SIGSEGV, writewatch, telemetry); C++ bridges `< 200 LOC` |
| [ADR-0003](0003-16kb-memory-and-wx-jit-model.md) | 16 KiB Memory Arena & Dual-Mapped W^X JIT | Proposed (Gate 2) | 4.5 GiB single sparse `memfd` (P2), `writable_executable_memory = false` default (P3), RW+RX I-cache flush (P4), upstream A64 register map (`x19/x20/x21`) with `x18` forbidden (P5) |
| [ADR-0004](0004-turnip-loader-and-driver-distribution.md) | Turnip A8xx Loader & Driver Distribution | Proposed (Gate 2) | Zero `DT_NEEDED libvulkan.so`; vendored `libadrenotools @ 8fae8ce` isolated ns (P1); bundled SHA-256 Turnip A8xx (>= Mesa `901c006e`, MRs 39874/44838/46551) + user ZIP import + `TU_DEBUG=sysmem` toggle |
| [ADR-0005](0005-twelve-crate-rust-workspace.md) | 12-Crate Rust Workspace & Dependency DAG | Proposed (Gate 2) | Single Cargo workspace at `emulator-core/src/main/rust/` with acyclic DAG, strict `unsafe` containment, Miri coverage on all lock-free crates |
| [ADR-0006](0006-cross-lto-pgo-and-no-sve-codegen.md) | Cross-LTO, PGO Pipeline & Zero-SVE Codegen | Proposed (Gate 2) | Strict `-sve,-sve2` / `+nosve` + Capstone JIT check; Fat LTO + Cross-LTO attempt with batched C ABI fallback; PGO ingest pipeline ready without unverified device claims |
| [ADR-0007](0007-host-and-ci-verification-without-adb.md) | Host & CI Verification Model Without Physical ADB | Proposed (Gate 2) | Deterministic host/CI verification matrix (`GATE-C1..C11`); explicit "unverified on device" labeling for FPS, thermal cliff, SELinux, Turnip rendering, and PGO until user sideload |
| [ADR-0008](0008-saf-vfs-and-xex-iso-streaming.md) | SAF VFS & Zero-Copy XEX/ISO/GOD Streaming | Proposed (Gate 2) | Persistable SAF tree URI -> detached `ParcelFileDescriptor` -> `pread` + read-ahead ring; zero JVM copies; zero `MANAGE_EXTERNAL_STORAGE` |
| [ADR-0009](0009-adaptive-pipeline-cache-and-storage.md) | Adaptive Pipeline Cache & Storage Budget | Proposed (Gate 2) | Adaptive cap `min(4 GiB, free_bytes - 2 GiB)`; driver SHA-256 + `pipelineCacheUUID` keying; `mmap`+`xxh3`+`zstd`+atomic rename on background flush thread |
| [ADR-0010](0010-keystore-and-offline-security-posture.md) | Keystore, Offline Privacy & Security Posture | Proposed (Gate 2) | Zero `INTERNET` permission in v1; local dev/RC keystore + Gate 4 user keystore; deterministic unsigned APK; `cargo-audit` & `gitleaks` |
