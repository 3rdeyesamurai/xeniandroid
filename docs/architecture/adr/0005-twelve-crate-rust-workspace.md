# ADR-0005: 14-Crate Rust Workspace & Dependency DAG

- **Status:** Proposed (Gate 2); amendment 1 Accepted (owner decision, 2026-12-24)
- **Date:** 2026-12-20; amended 2026-12-24
- **Inputs:** Gate 1 Decision #3, `PRD.md` v0.1 (§4.2, `NFR-5`, `NFR-6`), `FIRM-EXECUTION-PLAN.md`; amendment 1: owner decision 2 of 2026-12-24, [ADR-0012](0012-external-rust-crate-policy.md), [`../perf-60fps.md`](../perf-60fps.md)

> The file name keeps "twelve" so existing links stay valid. Gate 1 approved 12 crates; amendment 1 (below) approves two more, for 14.

## Context
All Android runtime layers and concurrency/safety-critical hot paths are implemented in Rust under `emulator-core/src/main/rust/`, producing a single staticlib (`libxenia_android_runtime.a`) linked into `:emulator-core`. Without a strict crate dependency DAG and `unsafe` containment policy, cross-crate coupling and unchecked `unsafe` blocks would degrade auditability and Miri testability.

## Decision
Organize `emulator-core/src/main/rust/` as a **single Cargo workspace** containing exactly the 14 approved crates (the 12 Gate 1 crates plus `gpu_mem_pool` and `xenos_texture` from amendment 1) with a strict **acyclic dependency DAG**:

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
  GMP["gpu_mem_pool (library, not linked into the runtime)"]
  XT["xenos_texture (library, not linked into the runtime)"]
  RT["xenia-android-runtime (Facade)"]

  WW --> PS
  EXB --> PS
  EXB --> WW
  XIR --> SAF
  ADPF --> TEL
  AUD --> TEL
  PCS --> TEL
  TUR --> TEL
  GMP --> PS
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
| 13 | `gpu_mem_pool` | `#![forbid(unsafe_code)]` (external crates per ADR-0012) | **Mandatory Miri** on `ZeroAllocTextureCache` and `DenseSlabPool` | Bookkeeping-only GPU allocation binning: offset sub-allocation (`offset-allocator`), generational texture-cache handles with intrusive LRU and timeline-gated retirement (`slotmap`), dense-first slab index. Owns no Vulkan or host memory and exports no FFI. |
| 14 | `xenos_texture` | `#![forbid(unsafe_code)]` | Pure-Rust, Miri-eligible (not mandatory) | Reference ports of upstream Xenos addressing: `Tiled2D`/`Tiled3D` tiled offsets, packed mip tail, `Endian` swap modes, `BlockCount`/`TexelCount` newtypes, plus decoder test oracles. Exports no FFI. |

## Consequences
- **Positive:** Zero cyclic dependencies; fast incremental compilation; clear ownership for Claude Fable milestones; strict Miri verification of every lock-free data structure (`GATE-C3`).
- **Negative:** Slightly more workspace boilerplate than a single crate; justified by strict `unsafe` isolation and Miri eligibility.

## Alternatives Considered
- **Single monolithic Rust crate:** Rejected because `forbid(unsafe_code)` cannot be enforced per subsystem and Miri runs become entangled with OS syscalls.

## Verification
- `cargo clippy --workspace --all-targets -- -D warnings` (`GATE-C2`), `cargo miri test` (`GATE-C3`), `check-unsafe-safety.sh` (`GATE-C8`).

---

## Amendment 1 (2026-12-24): `gpu_mem_pool` and `xenos_texture`

### Context
Commit `484985e` added `gpu_mem_pool` and `xenos_texture` to the workspace without an ADR, so the workspace had 14 crates against a cap of 12. Most of their code has no production caller. The Vulkan memory, render targets and texture loading they model are owned by upstream C++ (`src/xenia/gpu/vulkan/`, `src/xenia/gpu/render_target_cache.cc`, `src/xenia/gpu/texture_util.cc`). The owner decided to keep both crates (decision 2 of 2026-12-24).

### Decision
1. **The workspace has exactly 14 crates.** A 15th crate needs a new amendment.
2. **Responsibilities.**
   - `gpu_mem_pool` does pure bookkeeping for GPU-side allocation binning: offset sub-allocation, generational texture-cache handles with an intrusive LRU and timeline-gated retirement, and a dense-first slab index. It owns no memory: no `VkDeviceMemory`, no `mmap`, no `madvise`. It declares no `#[no_mangle]` symbol.
   - `xenos_texture` holds pure functions that port upstream Xenos addressing (`texture_address.h`, `texture_util.cc`, `xenos.h`). It also holds the `BlockCount`/`TexelCount` newtypes and decoders that serve only as test oracles. It declares no `#[no_mangle]` symbol.
3. **Allowed dependency edges.** These are the only edges allowed for the two crates:
   - `gpu_mem_pool → page_size`, used only for `host_page_size()` to size slabs. The external crates are `offset-allocator` and `slotmap` (ADR-0012).
   - `xenos_texture → (none)`. The newtypes move from `gpu_mem_pool` into `xenos_texture`, which removes the old `xenos_texture → gpu_mem_pool` edge.
   - The old `gpu_mem_pool → turnip_loader` edge is removed together with `sanitize_vulkan_memory_properties` (see [`../perf-60fps.md`](../perf-60fps.md) row G-6).
   - **`xenia-android-runtime` does not depend on either crate.** The old `pub use` re-exports are unused and are removed, so neither crate, nor `offset-allocator` or `slotmap`, is linked into the APK. Wiring either crate into a production path needs a new amendment that names the caller and the FFI contract.
   - No other crate may depend on `gpu_mem_pool` or `xenos_texture`. The graph stays acyclic.
4. **Containment.** Both crates use `#![forbid(unsafe_code)]` in addition to the §5 crate-root lints in `AGENTS.md`. `gpu_mem_pool` joins the mandatory Miri set (`ci-local.sh` `gate_miri` crate list). `xenos_texture` and `gpu_mem_pool` declare the `alloc_guard` test feature (ADR-0012 rule 6).

### Consequences
- The library-only crates add test time but no shipped code. Their value is tested reference behaviour (for example the corrected tiled-address formula) until a caller exists.
- `GATE-C8` (`check-unsafe-safety.sh`) counts 14 crate roots.

### Verification
- `cargo tree -p xenia-android-runtime --locked -e normal` lists neither `gpu_mem_pool` nor `xenos_texture`.
- `cargo tree -p gpu_mem_pool --locked -e normal` lists only `page_size`, `offset-allocator` (with `log`, `nonmax`) and `slotmap`.
- `cargo tree -p xenos_texture --locked -e normal` lists no dependency.
- `rg -n "no_mangle" emulator-core/src/main/rust/crates/gpu_mem_pool emulator-core/src/main/rust/crates/xenos_texture` finds nothing.
- `cargo +<miri toolchain> miri test -p gpu_mem_pool` passes.
