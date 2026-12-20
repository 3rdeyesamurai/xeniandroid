# ADR-0009: Adaptive Pipeline Cache & Storage Budget

- **Status:** Proposed (Gate 2)
- **Date:** 2026-12-20
- **Inputs:** Gate 1 Decision #3, `PRD.md` v0.1 (`FR-PLC-1..6`, `OQ-10`)

## Context
Translating Xbox 360 shaders to SPIR-V and compiling Adreno 830 Vulkan pipelines causes severe runtime stutter if uncached. Conversely, an unbounded cache can exhaust phone storage, and synchronous disk writes on the render thread stall frame pacing.

## Decision
Implement `pipeline_cache_store` in Rust with five strict invariants:
1. **Adaptive Storage Cap (Gate 1 Decision #3):**
   `effective_cap_bytes = min(user_max_bytes, 4 GiB, max(0, volume_free_bytes - 2 GiB))`.
   Re-evaluated via `statvfs` before every flush cycle. If free space falls below 2 GiB, eviction runs immediately and the store degrades cleanly to memory-only mode without crashing.
2. **Driver & Device Keying (`FR-PLC-3`):** Every cache namespace is keyed by `(driver_sha256, vendor_id, device_id, pipeline_cache_uuid, title_id)`. Switching or upgrading Turnip automatically isolates incompatible binary caches.
3. **Fast Storage Format:** Entries are indexed by 64-bit `xxh3` hash, compressed with `zstd` (level 1 for low CPU overhead), read via read-only `mmap` (or `pread` fallback), and evicted strictly Least-Recently-Used (LRU).
4. **Non-Blocking Background Flush (`FR-PLC-2`):** The Vulkan render thread only performs lock-free / short-RwLock in-memory lookups and enqueues dirty blobs onto a bounded channel (dropping oldest non-critical flush if full, never blocking). A low-priority background thread compresses and persists blobs.
5. **Crash-Safe Atomic Writes (`FR-PLC-5`):** Every persisted blob is written to `<key>.tmp` with a trailing `xxh3` checksum, `fsync`'d, and atomically `rename`'d into place. Corrupt entries detected on read are unlinked and treated as cache misses.

## Consequences
- **Positive:** Eliminates repeat shader-compile hitches without ever blocking the GPU Command Processor or filling user storage; crash-safe against sudden process kills.
- **Negative:** Slight RAM overhead for the in-memory LRU index (~1–2 MiB for tens of thousands of shaders).

## Verification
- Miri tests on the LRU index; fault-injection tests for simulated low disk space (< 2 GiB free), mid-write truncation, checksum corruption, and driver-UUID invalidation.
