# ADR-0002: FFI Boundary — `cxx` vs `#[repr(C)]` C ABI

- **Status:** Proposed (Gate 2). In the tree the control plane is `extern "C"` (`xe_rt_*`, `xenia_android_ffi.h`) and the emulator host is `xe_host_*` (`xenia_host.h`); no `cxx` crate is used. The audio hooks are the host's `RustAudioDriver` (`emulator-core/src/main/cpp/host/host_audio.cc`), not an upstream patch.
- **Date:** 2026-12-20
- **Inputs:** `PRD.md` v0.1 (`NG-10`, `NFR-3`, `GATE-C7`), `FIRM-EXECUTION-PLAN.md`

## Context
Xenia Core is C++20 while all Android runtime and hot-path crates (12 at Gate 1; 14 after ADR-0005 amendment 1) live in Rust (`emulator-core/src/main/rust/`). We must choose an FFI mechanism that:
1. Prevents type drift between C++ and Rust for structured control-plane calls.
2. Imposes **zero** heap allocation, zero locks, zero exception-unwinding overhead, and async-signal safety on real-time/hot paths.
3. Enforces the **< 200 LOC per C++ bridge** rule (`GATE-C7`) and **zero per-draw / per-instruction FFI crossings** (`NG-10`).

## Decision
Use a **two-tier FFI boundary** inside `xenia-android-runtime`:
1. **Control Plane (`#[cxx::bridge]`):** Used for structured, low-frequency calls (lifecycle init/launch/pause/stop, Driver Manager import/select/verify, SAF FD registration, TOML config loading, diagnostic bundle export, posture/surface updates). `cxx` generates compile-time type-checked C++ headers and prevents ABI mismatch without boilerplate.
2. **Data Plane / Hot Paths (`#[repr(C)] extern "C"`):** Used exclusively for:
   - `on_frame_presented(const XeFrameMetrics* metrics, XeFramePacingTarget* out)` (1 batched call per frame)
   - `audio_pipeline` AAudio callback hooks (zero-alloc SPSC; the host's `RustAudioDriver` feeds the ring, with no upstream patch)
   - `exception_bridge` async-signal-safe `SIGSEGV` registration & dirty-page mark
   - `writewatch_tracker` batched dirty-range drain (`XeDirtyRange*` caller-provided buffer)
   - `pipeline_cache_store` lookup / async-enqueue blob handles
   - `input_mapper` native `AInputEvent` state snapshot
   - `telemetry_ring` fixed-size 64-byte slot push
3. **Panic-Free Edge (`RK-12`):** Because release builds compile with `panic = "abort"`, all FFI entry points validate pointers/lengths, use checked arithmetic, and return explicit `i32` (`XeStatus`) error codes rather than panicking or throwing C++ exceptions across FFI.
4. **C++ Bridge Cap:** Every C++ bridge file in `emulator-core/src/main/cpp/bridges/` is strictly **< 200 LOC** (enforced by `scripts/ci/check-bridge-loc.sh`).

## Consequences
- **Positive:** Compile-time safety where payloads are complex (`cxx`); zero-overhead, async-signal-safe, Miri-testable POD structs on hot paths (`#[repr(C)]`); clean fallback if Cross-Language ThinLTO is unavailable (`ADR-0006`).
- **Negative:** Two FFI styles to maintain; mitigated by documenting every exported symbol in `contracts/ffi/*.md` and keeping `xenia_android_ffi.h` as the single C ABI header.

## Alternatives Considered
- **Pure `cxx` everywhere:** Rejected because `cxx` string/vec/exception bridging is unsuitable for async-signal-safe `SIGSEGV` handlers and real-time AAudio callbacks.
- **Pure hand-written C ABI everywhere:** Rejected for control plane because manual string/slice marshaling increases C++ bridge LOC and bug surface.

## Verification
- `GATE-C7` (`check-bridge-loc.sh`) verifies every bridge file `< 200 LOC`.
- Host unit tests verify `#[repr(C)]` struct sizes/alignments and null-pointer/invalid-argument error returns.
