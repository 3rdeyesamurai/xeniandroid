# ADR-0005: 12-Crate Rust Workspace & Dependency DAG

- **Status:** Proposed (Gate 2)
- **Date:** 2026-12-20
- **Inputs:** Gate 1 Decision #3, `PRD.md` v0.1 (§4.2, `NFR-5`, `NFR-6`), `FIRM-EXECUTION-PLAN.md`

## Context
All Android runtime layers and concurrency/safety-critical hot paths are implemented in Rust under `emulator-core/src/main/rust/`, producing a single staticlib (`libxenia_android_runtime.a`) linked into `:emulator-core`. Without a strict crate dependency DAG and `unsafe` containment policy, cross-crate coupling and unchecked `unsafe` blocks would degrade auditability and Miri testability.

## Decision
Organize `emulator-core/src/main/rust/` as a **single Cargo workspace** containing exactly the 12 Gate 1-approved crates with a strict **acyclic dependency DAG**:

```mermaid
flowchart BT
  PS["page_size"]
  TEL["telemetry_ring"]
  WW["writewatch_tracker"]
  EXB["exception_bridge"]
  SAF["saf_vfs"]
  XIR["xex_iso_reader"]
  ADPF["adpf_governor"]
  AUD["audio_pipeline"]
  TUR["turnip_loader"]
  PCS["pipeline_cache_store"]
  IM["input_mapper"]
  RT["xenia-android-runtime (Facade)"]

  WW --> PS
  EXB --> PS
  EXB --> WW
  XIR --> SAF
  ADPF --> TEL
  AUD --> TEL
  PCS --> TEL
  TUR --> TEL
  RT --> PS
  RT --> TEL
  RT --> WW
  RT --> EXB
  RT --> SAF
  RT --> XIR
  RT --> ADPF
  RT --> AUD
  RT --> TUR
  RT --> PCS
  RT --> IM
```

### Crate Containment & Miri Matrix

| # | Crate | `unsafe` Policy | Miri Eligibility | Primary Role |
|---|---|---|---|---|
| 1 | `xenia-android-runtime` | Minimal FFI pointer checks only | FFI validation unit tests | Top-level `extern "C"` (`xe_rt_*`) facade, lifecycle, panic-free `XeStatus` |
| 2 | `adpf_governor` | `#![forbid(unsafe_code)]` (NDK calls via trait) | Pure-Rust state machine under Miri | `AThermal` headroom (polled every 500 ms by the host tick) + ADPF two-tier hysteresis ladder |
| 3 | `audio_pipeline` | SPSC atomics + AAudio FFI seam | **Mandatory Miri** on SPSC ring | Exclusive LowLatency AAudio, 16000/3 µs pump, underrun fade, BT reconnect |
| 4 | `saf_vfs` | `pread`/`memfd` libc FFI only | Host mock-FD tests | SAF detached FD -> `pread` & `memfd` wrappers |
| 5 | `turnip_loader` | `memfd` + `android_dlopen_ext` FFI only | Pure-Rust ZIP/SHA-256/ELF tests | SHA-256 verify, Zip-Slip guard, `TU_DEBUG=sysmem`, isolated ns load |
| 6 | `page_size` | `sysconf`/`memfd_create`/`mmap` only | Pure-Rust alignment math under Miri | Runtime page size, 4.5 GiB sparse guest & dual-mapped W^X JIT `memfd` |
| 7 | `exception_bridge` | Minimal audited `sigaction`/`sigaltstack` | Host signal harness (OS-level) | Async-signal-safe `SIGSEGV` wrapper delegating ESR decode to C++ |
| 8 | `writewatch_tracker` | Safe LSE atomics + audited NEON intrinsics | **Mandatory Miri** on scalar bitmap & coalescer | Lock-free dirty-page bitmap & contiguous range merger |
| 9 | `pipeline_cache_store` | `mmap` read-only mapping only | **Mandatory Miri** on LRU index | Adaptive 4 GiB LRU (`xxh3`, `zstd`, atomic rename, async flush) |
| 10 | `xex_iso_reader` | `#![forbid(unsafe_code)]` | Pure-Rust prefetch ring under Miri | Zero-copy `pread` + read-ahead ring for ISO/GOD/XEX |
| 11 | `input_mapper` | `#![forbid(unsafe_code)]` | Pure-Rust deadzone/merger under Miri | Native `AInputEvent` trigger/brake/gas merger, deadzones, haptics |
| 12 | `telemetry_ring` | Lock-free atomic ring (minimal/zero unsafe) | **Mandatory Miri** on SPSC/MPSC ring | Cache-line-aligned ring buffer + CSV/JSON export |

## Consequences
- **Positive:** Zero cyclic dependencies; fast incremental compilation; clear ownership for Claude Fable milestones; strict Miri verification of every lock-free data structure (`GATE-C3`).
- **Negative:** Slightly more workspace boilerplate than a single crate; justified by strict `unsafe` isolation and Miri eligibility.

## Alternatives Considered
- **Single monolithic Rust crate:** Rejected because `forbid(unsafe_code)` cannot be enforced per subsystem and Miri runs become entangled with OS syscalls.

## Verification
- `cargo clippy --workspace --all-targets -- -D warnings` (`GATE-C2`), `cargo miri test` (`GATE-C3`), `check-unsafe-safety.sh` (`GATE-C8`).
