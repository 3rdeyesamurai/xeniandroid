# Binary Layout & Protocol: `telemetry_ring`

- **Schema Version:** `1.0.0` (`FR-TEL-6`)
- **JSON Export Schema:** [telemetry_ring.schema.json](telemetry_ring.schema.json)
- **Miri Requirement:** Lock-free ring push/pop and wrap-around MUST pass `cargo miri test` (`GATE-C3`).

---

## 1. Cache-Line-Aligned Ring Header (`#[repr(C, align(64))]`)

To eliminate false sharing between the producer (`xe_rt_on_frame_presented`, called by the host about twice a second with window averages) and consumers (Compose HUD, diagnostics exporter), `write_seq` and `read_seq` reside on **separate 64-byte cache lines**:

```rust
#[repr(C, align(64))]
pub struct TelemetryRingHeader {
    pub magic: u32,                // 0x5845544C ("XETL")
    pub version_major: u16,        // 1
    pub version_minor: u16,        // 0
    pub capacity_slots: u32,       // Power of 2 (default 4096 = 256 KiB ring)
    pub slot_size_bytes: u32,      // 64
    pub _pad0: [u8; 48],

    // Cache line 1: Producer-owned cursor
    pub write_seq: core::sync::atomic::AtomicU64,
    pub dropped_records: core::sync::atomic::AtomicU64,
    pub _pad1: [u8; 48],

    // Cache line 2: Consumer-owned cursor
    pub read_seq: core::sync::atomic::AtomicU64,
    pub _pad2: [u8; 56],
}
```

---

## 2. Fixed 64-Byte Slot Record (`#[repr(C, align(64))]`)

Every slot is exactly 64 bytes so one record fits in a single Oryon L1D cache line with zero heap allocations:

```rust
#[repr(C, align(64))]
pub struct TelemetrySlot {
    pub timestamp_ns: u64,                // offset 0..8   (CLOCK_MONOTONIC)
    pub frame_index: u64,                 // offset 8..16  (host frame counter since launch)
    pub frame_time_us: u32,               // offset 16..20
    pub cpu_work_us: u32,                 // offset 20..24
    pub gpu_work_us: u32,                 // offset 24..28
    pub thermal_headroom_x1000: u16,      // offset 28..30 (0..1500 -> 0.000..1.500)
    pub thermal_tier: u8,                 // offset 30     (0=Cool, 1=Warm/T1, 2=Throttled/T2)
    pub record_kind: u8,                  // offset 31     (1=Frame, 2=Thermal, 3=Audio, 4=Cache; only 1 is produced)
    pub gmem_loads: u16,                  // offset 32..34
    pub gmem_stores: u16,                 // offset 34..36
    pub fbo_switches: u16,                // offset 36..38
    pub shader_stalls: u16,               // offset 38..40
    pub audio_underruns_delta: u16,       // offset 40..42
    pub io_read_stalls_delta: u16,        // offset 42..44
    pub jit_cache_used_kib: u32,          // offset 44..48
    pub pipeline_cache_hit_permille: u16, // offset 48..50 (0..1000)
    pub adpf_target_fps: u8,              // offset 50
    pub flags: u8,                        // offset 51 (bit0=thermal_mode, bit1=sysmem_fallback, bit2=hud_on)
    pub _reserved: [u8; 12],              // offset 52..64
}
const _: () = assert!(core::mem::size_of::<TelemetrySlot>() == 64);
```

The ring header is 192 bytes (three cache lines) and the default capacity is `1 << 12` = 4096 slots (256 KiB). `xe_rt_on_frame_presented` fills `shader_stalls` from the Vulkan pipeline cache wait count, `audio_underruns_delta` from `xe_audio_get_stats`, and `pipeline_cache_hit_permille` from pipeline lookups in that window. `io_read_stalls_delta` stays 0. `adpf_target_fps` is the governor's target (60 at tier 0). `flags` bit 2 (`hud_on`) is part of the layout but the runtime does not set it.

---

## 3. Lock-Free Atomic Protocol (SPSC Fast Path)
1. **Producer (`push`):** concurrent producers are serialised by a mutex; the ring is lock-free with respect to the consumer.
   - Load `w = write_seq.load(Relaxed)` and `r = read_seq.load(Acquire)`.
   - If `w.wrapping_sub(r) >= capacity_slots as u64`, increment `dropped_records.fetch_add(1, Relaxed)` and return `XeStatus::RingFull` (never blocks).
   - Write `TelemetrySlot` into `slots[(w as usize) & (capacity_slots - 1)]`.
   - Publish via `write_seq.store(w.wrapping_add(1), Release)`.
   - Independently of ring occupancy, every push also publishes the slot to a seqlock snapshot (`latest_slot()`), which is what the HUD reads, so the HUD keeps updating when nobody drains the ring.
2. **Consumer (`pop_batch`):**
   - Load `r = read_seq.load(Relaxed)` and `w = write_seq.load(Acquire)`.
   - Read up to `min(w.wrapping_sub(r), out.len())` slots starting at `r & (capacity_slots - 1)`.
   - Advance via `read_seq.store(r.wrapping_add(n), Release)`.
3. **Export:** an export drains the ring (`pop_batch` until empty), so a second export taken immediately after the first is empty.
4. **CSV / JSON Export Mapping:**
   - JSON exports wrap header metadata (`schema_version`, `host_page_size_bytes`, `driver_sha256`, `verification_status`) + summary percentiles (`fps_median`, `frame_time_p95_ms`, `frame_time_p99_ms`) + `records[]` validated against [telemetry_ring.schema.json](telemetry_ring.schema.json).
   - CSV exports emit one row per `TelemetrySlot` with matching column names and a leading comment line `# schema_version=1.0.0`.
5. **Compact HUD snapshot (`xe_tel_snapshot_hud`):** the latest slot plus session totals. `shader_compile_stalls_total` is omitted until at least one frame record has been pushed. `pipeline_cache_hit_rate` is omitted until a pipeline lookup has been counted. `audio_underruns_total` is omitted until the audio engine has returned a stats snapshot. A missing field stays absent; the HUD shows `n/a` rather than a fabricated zero.
