# Contracts & Schemas Index

All FFI boundaries, binary ring layouts, configuration formats, and driver manifests are contract-first. Implementation agents (Claude Fable) MUST conform strictly to these specs; any required change goes through an `arch/contract-<slug>` branch.

## Contents

| File | Scope | Validation |
|---|---|---|
| [ffi/README.md](ffi/README.md) | Common `XeStatus` error codes, ownership/threading annotations, and `< 200 LOC` C++ bridge budget across all 12 crates | Manual + `GATE-C7` |
| [ffi/core-runtime-and-memory.md](ffi/core-runtime-and-memory.md) | FFI specs for `xenia-android-runtime` (the `xe_rt_*` facade), the emulator host C ABI (`xe_host_*`, `XeHostState`, status codes), `page_size`, `exception_bridge`, `writewatch_tracker` | Struct size/align tests |
| [ffi/media-and-io.md](ffi/media-and-io.md) | FFI specs for `audio_pipeline`, `saf_vfs`, `xex_iso_reader`, `input_mapper` | Struct size/align tests |
| [ffi/gpu-thermal-and-telemetry.md](ffi/gpu-thermal-and-telemetry.md) | FFI specs for `turnip_loader`, `pipeline_cache_store`, `adpf_governor`, `telemetry_ring` | Struct size/align tests |
| [telemetry_ring.md](telemetry_ring.md) | `#[repr(C, align(64))]` cache-line-aligned ring header & 64-byte slot binary layout + Acquire/Release protocol | Miri + unit tests |
| [telemetry_ring.schema.json](telemetry_ring.schema.json) | JSON Schema (Draft 2020-12) for `telemetry_ring` benchmark/diagnostic JSON exports (`schema_version = "1.0.0"`) | Validated vs [examples/telemetry-export.sample.json](examples/telemetry-export.sample.json) |
| [config.schema.json](config.schema.json) | JSON Schema (Draft 2020-12) for `xenia-canary.config.toml` & per-Title-ID overrides (merge precedence: user > per-game > base) | Validated vs [examples/xenia-canary.config.toml](examples/xenia-canary.config.toml) & [examples/per-game-override.toml](examples/per-game-override.toml) |
| [driver-manifest.schema.json](driver-manifest.schema.json) | JSON Schema (Draft 2020-12) for Driver Manager manifests & ZIP security constraints | Validated vs [examples/bundled-turnip-a8xx.manifest.json](examples/bundled-turnip-a8xx.manifest.json), which mirrors the live `app/src/main/assets/drivers/driver-manifest.json` byte-for-byte (`entry_library: "vulkan.ad08xx.so"`, strict 64-hex `zip_sha256`, `sha256_status: "pinned"`, `upstream_provenance`; no pending-pin sentinel is accepted). The shipped manifest is the only runtime copy; the example exists for schema validation and documentation. |
