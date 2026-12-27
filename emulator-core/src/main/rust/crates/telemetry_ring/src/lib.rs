#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use core::cell::UnsafeCell;
use core::fmt::Write as _;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::fs::File;
use std::io::Write as _;
use std::path::Path;
use std::sync::{Mutex, OnceLock, RwLock};

pub const STATUS_OK: i32 = 0;
pub const STATUS_INVALID_ARG: i32 = -1;
pub const STATUS_IO_ERROR: i32 = -5;
pub const STATUS_RING_FULL: i32 = -14;

/// Magic header: "XETL" (0x5845544C).
pub const TELEMETRY_MAGIC: u32 = 0x5845_544C;
pub const SCHEMA_VERSION_MAJOR: u16 = 1;
pub const SCHEMA_VERSION_MINOR: u16 = 0;
pub const SCHEMA_VERSION_STR: &str = "1.0.0";

/// `TelemetrySlot` flags bit definitions.
pub const FLAG_THERMAL_MODE: u8 = 1 << 0;
pub const FLAG_SYSMEM_FALLBACK: u8 = 1 << 1;
pub const FLAG_HUD_ON: u8 = 1 << 2;

/// `TelemetrySlot` `record_kind` enum values.
pub const RECORD_KIND_FRAME: u8 = 1;
pub const RECORD_KIND_THERMAL: u8 = 2;
pub const RECORD_KIND_AUDIO: u8 = 3;
pub const RECORD_KIND_CACHE: u8 = 4;

/// Cache-line-aligned ring header.
#[repr(C, align(64))]
#[allow(clippy::pub_underscore_fields)]
pub struct TelemetryRingHeader {
    pub magic: u32,
    pub version_major: u16,
    pub version_minor: u16,
    pub capacity_slots: u32,
    pub slot_size_bytes: u32,
    pub _pad0: [u8; 48],

    // Cache line 1: Producer-owned cursors
    pub write_seq: AtomicU64,
    pub dropped_records: AtomicU64,
    pub _pad1: [u8; 48],

    // Cache line 2: Consumer-owned cursor
    pub read_seq: AtomicU64,
    pub _pad2: [u8; 56],
}

/// Fixed 64-byte cache-line-aligned telemetry record.
#[repr(C, align(64))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::pub_underscore_fields)]
pub struct TelemetrySlot {
    pub timestamp_ns: u64,
    pub frame_index: u64,
    pub frame_time_us: u32,
    pub cpu_work_us: u32,
    pub gpu_work_us: u32,
    pub thermal_headroom_x1000: u16,
    pub thermal_tier: u8,
    pub record_kind: u8,
    pub gmem_loads: u16,
    pub gmem_stores: u16,
    pub fbo_switches: u16,
    pub shader_stalls: u16,
    pub audio_underruns_delta: u16,
    pub io_read_stalls_delta: u16,
    pub jit_cache_used_kib: u32,
    pub pipeline_cache_hit_permille: u16,
    pub adpf_target_fps: u8,
    pub flags: u8,
    pub _reserved: [u8; 12],
}

const _: () = assert!(core::mem::size_of::<TelemetryRingHeader>() == 192);
const _: () = assert!(core::mem::size_of::<TelemetrySlot>() == 64);

impl Default for TelemetrySlot {
    fn default() -> Self {
        Self {
            timestamp_ns: 0,
            frame_index: 0,
            frame_time_us: 0,
            cpu_work_us: 0,
            gpu_work_us: 0,
            thermal_headroom_x1000: 0,
            thermal_tier: 0,
            record_kind: RECORD_KIND_FRAME,
            gmem_loads: 0,
            gmem_stores: 0,
            fbo_switches: 0,
            shader_stalls: 0,
            audio_underruns_delta: 0,
            io_read_stalls_delta: 0,
            jit_cache_used_kib: 0,
            pipeline_cache_hit_permille: 0,
            adpf_target_fps: 30,
            flags: 0,
            _reserved: [0; 12],
        }
    }
}

/// Session metadata embedded in JSON exports matching `telemetry_ring.schema.json`.
#[derive(Debug, Clone)]
pub struct SessionMetadata {
    pub title_id: String,
    pub device_model: String,
    pub host_page_size_bytes: usize,
    pub driver_name: String,
    pub driver_sha256: String,
    pub driver_status: String,
    pub tu_debug_sysmem: bool,
    pub audio_mode: String,
    pub verification_status: String,
}

impl Default for SessionMetadata {
    fn default() -> Self {
        Self {
            title_id: "00000000".to_owned(),
            device_model: "host-ci-synthetic-runner".to_owned(),
            host_page_size_bytes: 16_384,
            driver_name: "Turnip A8xx (Mesa 26.3.2+ pinned)".to_owned(),
            driver_sha256: "0".repeat(64),
            driver_status: "Verified".to_owned(),
            tu_debug_sysmem: false,
            audio_mode: "AAudioExclusiveLowLatency".to_owned(),
            verification_status: "host_simulated".to_owned(),
        }
    }
}

/// Packs a 64-byte `TelemetrySlot` into 8 `u64` words without `unsafe` transmutes.
#[allow(clippy::used_underscore_binding)]
fn pack_slot_words(s: &TelemetrySlot) -> [u64; 8] {
    let w2 = u64::from(s.frame_time_us) | (u64::from(s.cpu_work_us) << 32);
    let w3 = u64::from(s.gpu_work_us)
        | (u64::from(s.thermal_headroom_x1000) << 32)
        | (u64::from(s.thermal_tier) << 48)
        | (u64::from(s.record_kind) << 56);
    let w4 = u64::from(s.gmem_loads)
        | (u64::from(s.gmem_stores) << 16)
        | (u64::from(s.fbo_switches) << 32)
        | (u64::from(s.shader_stalls) << 48);
    let w5 = u64::from(s.audio_underruns_delta)
        | (u64::from(s.io_read_stalls_delta) << 16)
        | (u64::from(s.jit_cache_used_kib) << 32);
    let w6 = u64::from(s.pipeline_cache_hit_permille)
        | (u64::from(s.adpf_target_fps) << 16)
        | (u64::from(s.flags) << 24)
        | (u64::from(u32::from_le_bytes([
            s._reserved[0],
            s._reserved[1],
            s._reserved[2],
            s._reserved[3],
        ])) << 32);
    let w7 = u64::from_le_bytes([
        s._reserved[4],
        s._reserved[5],
        s._reserved[6],
        s._reserved[7],
        s._reserved[8],
        s._reserved[9],
        s._reserved[10],
        s._reserved[11],
    ]);
    [s.timestamp_ns, s.frame_index, w2, w3, w4, w5, w6, w7]
}

/// Unpacks 8 `u64` words back into a 64-byte `TelemetrySlot`.
#[allow(clippy::cast_possible_truncation)]
fn unpack_slot_words(w: [u64; 8]) -> TelemetrySlot {
    let r0 = ((w[6] >> 32) as u32).to_le_bytes();
    let r1 = w[7].to_le_bytes();
    TelemetrySlot {
        timestamp_ns: w[0],
        frame_index: w[1],
        frame_time_us: w[2] as u32,
        cpu_work_us: (w[2] >> 32) as u32,
        gpu_work_us: w[3] as u32,
        thermal_headroom_x1000: (w[3] >> 32) as u16,
        thermal_tier: (w[3] >> 48) as u8,
        record_kind: (w[3] >> 56) as u8,
        gmem_loads: w[4] as u16,
        gmem_stores: (w[4] >> 16) as u16,
        fbo_switches: (w[4] >> 32) as u16,
        shader_stalls: (w[4] >> 48) as u16,
        audio_underruns_delta: w[5] as u16,
        io_read_stalls_delta: (w[5] >> 16) as u16,
        jit_cache_used_kib: (w[5] >> 32) as u32,
        pipeline_cache_hit_permille: w[6] as u16,
        adpf_target_fps: (w[6] >> 16) as u8,
        flags: (w[6] >> 24) as u8,
        _reserved: [
            r0[0], r0[1], r0[2], r0[3], r1[0], r1[1], r1[2], r1[3], r1[4], r1[5], r1[6], r1[7],
        ],
    }
}

/// Lock-free SPSC telemetry ring buffer with seqlock-protected `latest_slot()` snapshot (`CR-M1`).
/// Separate producer and consumer serialization guards prevent data races if multiple FFI threads
/// call `push()` or `pop_batch()` concurrently, while keeping producer and consumer completely
/// lock-free with respect to each other.
pub struct TelemetryRing {
    header: TelemetryRingHeader,
    slots: Box<[UnsafeCell<TelemetrySlot>]>,
    mask: usize,
    producer_lock: Mutex<()>,
    consumer_lock: Mutex<()>,
    latest_seq: AtomicU64,
    latest_words: [AtomicU64; 8],
    hud_frames: AtomicU64,
    hud_shader_stalls: AtomicU64,
    hud_audio_underruns: AtomicU64,
    hud_pipeline_hits: AtomicU64,
    hud_pipeline_lookups: AtomicU64,
    hud_audio_live: AtomicBool,
}

// SAFETY: SPSC protocol synchronizes producer vs consumer via Acquire/Release on write_seq and read_seq;
// producer_lock and consumer_lock serialize same-role callers; latest_slot uses atomic seqlock words.
unsafe impl Sync for TelemetryRing {}

impl TelemetryRing {
    /// Creates a new telemetry ring with power-of-two capacity.
    #[must_use]
    pub fn new(capacity_slots: usize) -> Option<Self> {
        let cap_u32 = u32::try_from(capacity_slots).ok()?;
        if capacity_slots == 0 || !capacity_slots.is_power_of_two() {
            return None;
        }
        let mut slots = Vec::with_capacity(capacity_slots);
        for _ in 0..capacity_slots {
            slots.push(UnsafeCell::new(TelemetrySlot::default()));
        }
        Some(Self {
            header: TelemetryRingHeader {
                magic: TELEMETRY_MAGIC,
                version_major: SCHEMA_VERSION_MAJOR,
                version_minor: SCHEMA_VERSION_MINOR,
                capacity_slots: cap_u32,
                slot_size_bytes: 64,
                _pad0: [0; 48],
                write_seq: AtomicU64::new(0),
                dropped_records: AtomicU64::new(0),
                _pad1: [0; 48],
                read_seq: AtomicU64::new(0),
                _pad2: [0; 56],
            },
            slots: slots.into_boxed_slice(),
            mask: capacity_slots - 1,
            producer_lock: Mutex::new(()),
            consumer_lock: Mutex::new(()),
            latest_seq: AtomicU64::new(0),
            latest_words: [const { AtomicU64::new(0) }; 8],
            hud_frames: AtomicU64::new(0),
            hud_shader_stalls: AtomicU64::new(0),
            hud_audio_underruns: AtomicU64::new(0),
            hud_pipeline_hits: AtomicU64::new(0),
            hud_pipeline_lookups: AtomicU64::new(0),
            hud_audio_live: AtomicBool::new(false),
        })
    }

    #[must_use]
    pub const fn header(&self) -> &TelemetryRingHeader {
        &self.header
    }

    /// Producer push (lock-free vs consumer; serialized across concurrent producers).
    /// Returns false and increments `dropped_records` when full; `latest_slot()` still reflects the slot.
    pub fn push(&self, slot: TelemetrySlot) -> bool {
        let Ok(_pguard) = self.producer_lock.lock() else {
            return false;
        };
        // Publish atomic seqlock snapshot for latest_slot() (pure atomic, zero UnsafeCell race).
        // The snapshot is independent of ring occupancy so the HUD keeps updating when nobody drains.
        let words = pack_slot_words(&slot);
        let seq = self.latest_seq.load(Ordering::Relaxed);
        self.latest_seq.store(seq.wrapping_add(1), Ordering::SeqCst);
        for (dst, &val) in self.latest_words.iter().zip(&words) {
            dst.store(val, Ordering::Relaxed);
        }
        self.latest_seq
            .store(seq.wrapping_add(2), Ordering::Release);

        self.hud_frames.fetch_add(1, Ordering::Relaxed);
        self.hud_shader_stalls
            .fetch_add(u64::from(slot.shader_stalls), Ordering::Relaxed);
        self.hud_audio_underruns
            .fetch_add(u64::from(slot.audio_underruns_delta), Ordering::Relaxed);

        let w = self.header.write_seq.load(Ordering::Relaxed);
        let r = self.header.read_seq.load(Ordering::Acquire);
        if w.wrapping_sub(r) >= u64::from(self.header.capacity_slots) {
            self.header.dropped_records.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        #[allow(clippy::cast_possible_truncation)]
        let idx = (w as usize) & self.mask;
        // SAFETY: Producer exclusively owns slot at w before Release store to write_seq.
        unsafe {
            *self.slots[idx].get() = slot;
        }

        self.header
            .write_seq
            .store(w.wrapping_add(1), Ordering::Release);
        true
    }

    /// Records one host window of pipeline lookups for the HUD hit rate.
    pub fn note_pipeline_window(&self, hits: u32, lookups: u32) {
        self.hud_pipeline_hits
            .fetch_add(u64::from(hits.min(lookups)), Ordering::Relaxed);
        self.hud_pipeline_lookups
            .fetch_add(u64::from(lookups), Ordering::Relaxed);
    }

    /// Marks that the audio engine has reported a stats snapshot.
    pub fn note_audio_live(&self) {
        self.hud_audio_live.store(true, Ordering::Relaxed);
    }

    /// Session totals for the compact HUD snapshot. Absent fields stay omitted.
    #[must_use]
    pub fn hud_counters(&self) -> HudCounters {
        let frames = self.hud_frames.load(Ordering::Relaxed);
        let lookups = self.hud_pipeline_lookups.load(Ordering::Relaxed);
        HudCounters {
            shader_compile_stalls_total: (frames > 0)
                .then(|| self.hud_shader_stalls.load(Ordering::Relaxed)),
            pipeline_cache_hit_rate: (lookups > 0).then(|| {
                let hits = self.hud_pipeline_hits.load(Ordering::Relaxed);
                #[allow(clippy::cast_precision_loss)]
                let rate = (hits as f64) / (lookups as f64);
                rate
            }),
            audio_underruns_total: self
                .hud_audio_live
                .load(Ordering::Relaxed)
                .then(|| self.hud_audio_underruns.load(Ordering::Relaxed)),
        }
    }
}

/// Optional HUD counters. `None` means the producer has not measured that field yet.
#[derive(Debug, Clone, Copy, Default)]
pub struct HudCounters {
    pub shader_compile_stalls_total: Option<u64>,
    pub pipeline_cache_hit_rate: Option<f64>,
    pub audio_underruns_total: Option<u64>,
}

impl TelemetryRing {
    /// Consumer batch pop (lock-free vs producer; serialized across concurrent consumers).
    /// Returns number of slots popped into out.
    pub fn pop_batch(&self, out: &mut [TelemetrySlot]) -> usize {
        let Ok(_cguard) = self.consumer_lock.lock() else {
            return 0;
        };
        let r = self.header.read_seq.load(Ordering::Relaxed);
        let w = self.header.write_seq.load(Ordering::Acquire);
        let avail = w.wrapping_sub(r);
        #[allow(clippy::cast_possible_truncation)]
        let n = usize::min(avail as usize, out.len());
        for (i, dst) in out.iter_mut().take(n).enumerate() {
            #[allow(clippy::cast_possible_truncation)]
            let idx = (r.wrapping_add(i as u64) as usize) & self.mask;
            // SAFETY: Consumer exclusively reads slot in [r, r + n) after Acquire load of write_seq.
            *dst = unsafe { *self.slots[idx].get() };
        }
        if n > 0 {
            self.header
                .read_seq
                .store(r.wrapping_add(n as u64), Ordering::Release);
        }
        n
    }

    /// Non-blocking, data-race-free seqlock snapshot of the latest published slot (if any).
    #[must_use]
    pub fn latest_slot(&self) -> Option<TelemetrySlot> {
        for _ in 0..64 {
            let s1 = self.latest_seq.load(Ordering::Acquire);
            if s1 == 0 {
                return None;
            }
            if (s1 & 1) != 0 {
                core::hint::spin_loop();
                continue;
            }
            let mut words = [0u64; 8];
            for (dst, src) in words.iter_mut().zip(&self.latest_words) {
                *dst = src.load(Ordering::Relaxed);
            }
            core::sync::atomic::fence(Ordering::SeqCst);
            let s2 = self.latest_seq.load(Ordering::Acquire);
            if s1 == s2 {
                return Some(unpack_slot_words(words));
            }
        }
        None
    }

    #[must_use]
    pub fn dropped_records(&self) -> u64 {
        self.header.dropped_records.load(Ordering::Relaxed)
    }
}

fn record_kind_str(kind: u8) -> &'static str {
    match kind {
        RECORD_KIND_THERMAL => "thermal",
        RECORD_KIND_AUDIO => "audio",
        RECORD_KIND_CACHE => "cache",
        _ => "frame",
    }
}

fn normalize_target_fps(fps: u8) -> u8 {
    match fps {
        20 | 24 | 30 | 60 => fps,
        _ => 30,
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

fn percentile_us(sorted_us: &[u32], pct_num: usize, pct_den: usize) -> f64 {
    if sorted_us.is_empty() {
        return 0.0;
    }
    let idx = ((sorted_us.len() - 1) * pct_num) / pct_den;
    f64::from(sorted_us[idx]) / 1000.0
}

/// Serializes records + metadata into JSON matching `telemetry_ring.schema.json`.
#[must_use]
pub fn format_export_json(
    meta: &SessionMetadata,
    records: &[TelemetrySlot],
    dropped_records: u64,
) -> String {
    let mut frame_times: Vec<u32> = records
        .iter()
        .filter(|r| r.frame_time_us > 0)
        .map(|r| r.frame_time_us)
        .collect();
    frame_times.sort_unstable();

    let median_ms = percentile_us(&frame_times, 50, 100);
    let fps_median = if median_ms > 0.0 {
        1000.0 / median_ms
    } else {
        0.0
    };
    let p95_ms = percentile_us(&frame_times, 95, 100);
    let p99_ms = percentile_us(&frame_times, 99, 100);

    let shader_stalls_total: u64 = records.iter().map(|r| u64::from(r.shader_stalls)).sum();
    let audio_underruns_total: u64 = records
        .iter()
        .map(|r| u64::from(r.audio_underruns_delta))
        .sum();
    let peak_tier = records
        .iter()
        .map(|r| r.thermal_tier.min(2))
        .max()
        .unwrap_or(0);
    let hit_rate = if records.is_empty() {
        0.0
    } else {
        let sum: u64 = records
            .iter()
            .map(|r| u64::from(r.pipeline_cache_hit_permille.min(1000)))
            .sum();
        #[allow(clippy::cast_precision_loss)]
        let avg = (sum as f64) / (records.len() as f64) / 1000.0;
        avg.clamp(0.0, 1.0)
    };

    let page_size = match meta.host_page_size_bytes {
        16_384 => 16_384,
        65_536 => 65_536,
        _ => 1usize << 12,
    };

    let mut out = String::with_capacity(512 + records.len() * 256);
    let _ = write!(
        out,
        "{{\n  \"schema_version\": \"{SCHEMA_VERSION_STR}\",\n  \"session\": {{\n    \"title_id\": \"{}\",\n    \"device_model\": \"{}\",\n    \"host_page_size_bytes\": {page_size},\n    \"driver_name\": \"{}\",\n    \"driver_sha256\": \"{}\",\n    \"driver_status\": \"{}\",\n    \"tu_debug_sysmem\": {},\n    \"audio_mode\": \"{}\",\n    \"verification_status\": \"{}\"\n  }},\n  \"summary\": {{\n    \"frame_count\": {},\n    \"dropped_records\": {dropped_records},\n    \"fps_median\": {fps_median:.3},\n    \"frame_time_p95_ms\": {p95_ms:.3},\n    \"frame_time_p99_ms\": {p99_ms:.3},\n    \"shader_compile_stalls_total\": {shader_stalls_total},\n    \"pipeline_cache_hit_rate\": {hit_rate:.4},\n    \"audio_underruns_total\": {audio_underruns_total},\n    \"peak_thermal_tier\": {peak_tier}\n  }},\n  \"records\": [",
        json_escape(&meta.title_id),
        json_escape(&meta.device_model),
        json_escape(&meta.driver_name),
        json_escape(&meta.driver_sha256),
        json_escape(&meta.driver_status),
        meta.tu_debug_sysmem,
        json_escape(&meta.audio_mode),
        json_escape(&meta.verification_status),
        records.len(),
    );

    for (i, r) in records.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let headroom = (f64::from(r.thermal_headroom_x1000) / 1000.0).clamp(0.0, 2.0);
        let tier = r.thermal_tier.min(2);
        let fps = normalize_target_fps(r.adpf_target_fps);
        let hit_pm = r.pipeline_cache_hit_permille.min(1000);
        let _ = write!(
            out,
            "\n    {{\n      \"timestamp_ns\": {},\n      \"frame_index\": {},\n      \"record_kind\": \"{}\",\n      \"frame_time_us\": {},\n      \"cpu_work_us\": {},\n      \"gpu_work_us\": {},\n      \"thermal_headroom\": {headroom:.3},\n      \"thermal_tier\": {tier},\n      \"adpf_target_fps\": {fps},\n      \"gmem_loads\": {},\n      \"gmem_stores\": {},\n      \"fbo_switches\": {},\n      \"shader_stalls\": {},\n      \"audio_underruns_delta\": {},\n      \"io_read_stalls_delta\": {},\n      \"jit_cache_used_kib\": {},\n      \"pipeline_cache_hit_permille\": {hit_pm},\n      \"flags\": {}\n    }}",
            r.timestamp_ns,
            r.frame_index,
            record_kind_str(r.record_kind),
            r.frame_time_us,
            r.cpu_work_us,
            r.gpu_work_us,
            r.gmem_loads,
            r.gmem_stores,
            r.fbo_switches,
            r.shader_stalls,
            r.audio_underruns_delta,
            r.io_read_stalls_delta,
            r.jit_cache_used_kib,
            r.flags,
        );
    }
    out.push_str("\n  ]\n}\n");
    out
}

/// Serializes records into CSV with leading `schema_version` comment.
#[must_use]
pub fn format_export_csv(records: &[TelemetrySlot]) -> String {
    let mut out = String::with_capacity(192 + records.len() * 96);
    out.push_str("# schema_version=1.0.0\n");
    out.push_str("timestamp_ns,frame_index,record_kind,frame_time_us,cpu_work_us,gpu_work_us,thermal_headroom,thermal_tier,adpf_target_fps,gmem_loads,gmem_stores,fbo_switches,shader_stalls,audio_underruns_delta,io_read_stalls_delta,jit_cache_used_kib,pipeline_cache_hit_permille,flags\n");
    for r in records {
        let headroom = (f64::from(r.thermal_headroom_x1000) / 1000.0).clamp(0.0, 2.0);
        let _ = writeln!(
            out,
            "{},{},{},{},{},{},{headroom:.3},{},{},{},{},{},{},{},{},{},{},{}",
            r.timestamp_ns,
            r.frame_index,
            record_kind_str(r.record_kind),
            r.frame_time_us,
            r.cpu_work_us,
            r.gpu_work_us,
            r.thermal_tier.min(2),
            normalize_target_fps(r.adpf_target_fps),
            r.gmem_loads,
            r.gmem_stores,
            r.fbo_switches,
            r.shader_stalls,
            r.audio_underruns_delta,
            r.io_read_stalls_delta,
            r.jit_cache_used_kib,
            r.pipeline_cache_hit_permille.min(1000),
            r.flags,
        );
    }
    out
}

static GLOBAL_RING: OnceLock<TelemetryRing> = OnceLock::new();
static GLOBAL_META: OnceLock<RwLock<SessionMetadata>> = OnceLock::new();

/// Returns the process-global telemetry ring (default capacity 1 << 12 slots = 256 KiB).
#[must_use]
#[allow(clippy::missing_panics_doc)]
pub fn global_ring() -> &'static TelemetryRing {
    GLOBAL_RING
        .get_or_init(|| TelemetryRing::new(1 << 12).expect("power-of-two default ring capacity"))
}

/// Updates process-global session metadata used by JSON exports.
pub fn set_session_metadata(meta: SessionMetadata) {
    let lock = GLOBAL_META.get_or_init(|| RwLock::new(SessionMetadata::default()));
    if let Ok(mut guard) = lock.write() {
        *guard = meta;
    }
}

#[must_use]
pub fn get_session_metadata() -> SessionMetadata {
    let lock = GLOBAL_META.get_or_init(|| RwLock::new(SessionMetadata::default()));
    lock.read()
        .map_or_else(|_| SessionMetadata::default(), |g| g.clone())
}

/// Drains buffered records from the global ring and exports them as JSON (0) or CSV (1).
///
/// # Errors
/// Returns negative status on invalid format or I/O failure.
pub fn export_global_to_path(path: &Path, format: u8) -> Result<usize, i32> {
    let ring = global_ring();
    let mut records = Vec::new();
    let mut batch = [TelemetrySlot::default(); 64];
    loop {
        let n = ring.pop_batch(&mut batch);
        if n == 0 {
            break;
        }
        records.extend_from_slice(&batch[..n]);
    }
    let content = match format {
        0 => format_export_json(&get_session_metadata(), &records, ring.dropped_records()),
        1 => format_export_csv(&records),
        _ => return Err(STATUS_INVALID_ARG),
    };
    let mut file = File::create(path).map_err(|_| STATUS_IO_ERROR)?;
    file.write_all(content.as_bytes())
        .map_err(|_| STATUS_IO_ERROR)?;
    file.sync_all().map_err(|_| STATUS_IO_ERROR)?;
    Ok(records.len())
}

/// FFI export: returns size of `TelemetryRingHeader` (192 bytes).
#[no_mangle]
pub extern "C" fn xe_telemetry_header_size() -> usize {
    core::mem::size_of::<TelemetryRingHeader>()
}

/// FFI export: returns size of `TelemetrySlot` (64 bytes).
#[no_mangle]
pub extern "C" fn xe_telemetry_slot_size() -> usize {
    core::mem::size_of::<TelemetrySlot>()
}

/// FFI export: pushes one 64-byte cache-line-aligned telemetry record into the global ring.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_tel_push_record(record_64b: *const u8) -> i32 {
    if record_64b.is_null() {
        return STATUS_INVALID_ARG;
    }
    // SAFETY: Caller provides pointer to 64-byte TelemetrySlot; read_unaligned handles any alignment.
    let slot = unsafe { core::ptr::read_unaligned(record_64b.cast::<TelemetrySlot>()) };
    if global_ring().push(slot) {
        STATUS_OK
    } else {
        STATUS_RING_FULL
    }
}

/// Compact HUD summary of one slot. `driver_name` is the driver that renders, from the session
/// metadata. The governor's headroom is exactly zero until the platform has given a reading, so a
/// zero is left out and never shown as a measurement.
fn format_hud_json(
    slot: &TelemetrySlot,
    dropped_records: u64,
    driver_name: &str,
    counters: HudCounters,
) -> String {
    let fps = if slot.frame_time_us > 0 {
        1_000_000.0 / f64::from(slot.frame_time_us)
    } else {
        0.0
    };
    let headroom = if slot.thermal_headroom_x1000 > 0 {
        format!(
            ",\"thermal_headroom\":{:.3}",
            f64::from(slot.thermal_headroom_x1000) / 1000.0
        )
    } else {
        String::new()
    };
    let mut extras = String::new();
    if let Some(stalls) = counters.shader_compile_stalls_total {
        let _ = write!(extras, ",\"shader_compile_stalls_total\":{stalls}");
    }
    if let Some(hit_rate) = counters.pipeline_cache_hit_rate {
        let _ = write!(extras, ",\"pipeline_cache_hit_rate\":{hit_rate:.4}");
    }
    if let Some(underruns) = counters.audio_underruns_total {
        let _ = write!(extras, ",\"audio_underruns_total\":{underruns}");
    }
    format!(
        "{{\"frame_index\":{},\"fps\":{fps:.1},\"frame_time_us\":{},\"thermal_tier\":{},\"adpf_target_fps\":{},\"dropped_records\":{dropped_records}{headroom}{extras},\"driver_name\":\"{}\"}}",
        slot.frame_index,
        slot.frame_time_us,
        slot.thermal_tier.min(2),
        normalize_target_fps(slot.adpf_target_fps),
        json_escape(driver_name),
    )
}

/// FFI export: writes a compact JSON HUD summary snapshot of the latest telemetry slot.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_tel_snapshot_hud(
    out_json_buf: *mut u8,
    buf_cap: usize,
    out_len: *mut usize,
) -> i32 {
    if out_len.is_null() || (buf_cap > 0 && out_json_buf.is_null()) {
        return STATUS_INVALID_ARG;
    }
    let ring = global_ring();
    let json = format_hud_json(
        &ring.latest_slot().unwrap_or_default(),
        ring.dropped_records(),
        &get_session_metadata().driver_name,
        ring.hud_counters(),
    );
    let bytes = json.as_bytes();
    let copy_len = usize::min(bytes.len(), buf_cap);
    if copy_len > 0 {
        // SAFETY: out_json_buf is non-null and caller guarantees buf_cap writable bytes.
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), out_json_buf, copy_len);
        }
    }
    // SAFETY: out_len was checked non-null.
    unsafe {
        *out_len = copy_len;
    }
    STATUS_OK
}

/// FFI export: exports buffered ring records to JSON (format = 0) or CSV (format = 1).
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_tel_export(out_path_utf8: *const u8, path_len: usize, format: u8) -> i32 {
    if out_path_utf8.is_null() || path_len == 0 {
        return STATUS_INVALID_ARG;
    }
    // SAFETY: out_path_utf8 is non-null and caller guarantees path_len readable bytes.
    let raw = unsafe { core::slice::from_raw_parts(out_path_utf8, path_len) };
    let Ok(path_str) = core::str::from_utf8(raw) else {
        return STATUS_INVALID_ARG;
    };
    match export_global_to_path(Path::new(path_str), format) {
        Ok(_) => STATUS_OK,
        Err(status) => status,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn hud_json_names_the_driver_and_omits_a_missing_headroom() {
        let mut slot = TelemetrySlot {
            frame_index: 7,
            frame_time_us: 33_333,
            thermal_tier: 1,
            adpf_target_fps: 24,
            ..TelemetrySlot::default()
        };
        assert_eq!(
            format_hud_json(&slot, 0, "System \"Vulkan\" driver", HudCounters::default()),
            "{\"frame_index\":7,\"fps\":30.0,\"frame_time_us\":33333,\"thermal_tier\":1,\"adpf_target_fps\":24,\"dropped_records\":0,\"driver_name\":\"System \\\"Vulkan\\\" driver\"}"
        );
        slot.thermal_headroom_x1000 = 937;
        assert!(format_hud_json(&slot, 2, "x", HudCounters::default())
            .contains("\"dropped_records\":2,\"thermal_headroom\":0.937,"));
        let measured = format_hud_json(
            &slot,
            0,
            "x",
            HudCounters {
                shader_compile_stalls_total: Some(4),
                pipeline_cache_hit_rate: Some(0.975),
                audio_underruns_total: Some(1),
            },
        );
        assert!(measured.contains("\"shader_compile_stalls_total\":4"));
        assert!(measured.contains("\"pipeline_cache_hit_rate\":0.9750"));
        assert!(measured.contains("\"audio_underruns_total\":1"));
    }

    #[test]
    fn ring_push_pop_wrap_and_drop() {
        let ring = TelemetryRing::new(4).expect("power of 2");
        assert_eq!(ring.header().magic, TELEMETRY_MAGIC);

        for i in 0..4u64 {
            assert!(ring.push(TelemetrySlot {
                frame_index: i,
                flags: FLAG_THERMAL_MODE | FLAG_HUD_ON,
                ..TelemetrySlot::default()
            }));
        }
        assert!(!ring.push(TelemetrySlot {
            frame_index: 99,
            ..TelemetrySlot::default()
        }));
        assert_eq!(ring.dropped_records(), 1);
        // A full ring still publishes the newest slot for the HUD snapshot.
        assert_eq!(ring.latest_slot().expect("latest").frame_index, 99);

        let mut buf = [TelemetrySlot::default(); 2];
        assert_eq!(ring.pop_batch(&mut buf), 2);
        assert_eq!(buf[0].frame_index, 0);
        assert_eq!(buf[1].frame_index, 1);

        assert!(ring.push(TelemetrySlot {
            frame_index: 4,
            ..TelemetrySlot::default()
        }));
        assert!(ring.push(TelemetrySlot {
            frame_index: 5,
            ..TelemetrySlot::default()
        }));

        let mut all = [TelemetrySlot::default(); 4];
        assert_eq!(ring.pop_batch(&mut all), 4);
        assert_eq!(
            all.iter().map(|s| s.frame_index).collect::<Vec<_>>(),
            vec![2, 3, 4, 5]
        );
    }

    #[test]
    fn spsc_concurrent_miri_safe() {
        let ring = Arc::new(TelemetryRing::new(8).expect("valid cap"));
        let producer = Arc::clone(&ring);
        let total = 32u64;

        let handle = thread::spawn(move || {
            for i in 0..total {
                let slot = TelemetrySlot {
                    frame_index: i,
                    frame_time_us: 16_667,
                    flags: FLAG_SYSMEM_FALLBACK,
                    ..TelemetrySlot::default()
                };
                while !producer.push(slot) {
                    thread::yield_now();
                }
            }
        });

        let mut received = Vec::with_capacity(32);
        let mut batch = [TelemetrySlot::default(); 4];
        while received.len() < 32 {
            let n = ring.pop_batch(&mut batch);
            for slot in batch.iter().take(n) {
                received.push(slot.frame_index);
            }
            if n == 0 {
                thread::yield_now();
            }
        }
        handle.join().expect("producer join");
        let expected: Vec<u64> = (0..total).collect();
        assert_eq!(received, expected);
    }

    #[test]
    fn export_json_and_csv_format_contract() {
        let meta = SessionMetadata {
            title_id: "544307D5".to_owned(),
            ..SessionMetadata::default()
        };
        let slots = vec![
            TelemetrySlot {
                timestamp_ns: 1_000_000_000,
                frame_index: 1,
                frame_time_us: 33_333,
                cpu_work_us: 11_200,
                gpu_work_us: 16_800,
                thermal_headroom_x1000: 420,
                thermal_tier: 0,
                record_kind: RECORD_KIND_FRAME,
                pipeline_cache_hit_permille: 985,
                adpf_target_fps: 30,
                ..TelemetrySlot::default()
            },
            TelemetrySlot {
                timestamp_ns: 1_033_333_000,
                frame_index: 2,
                frame_time_us: 33_400,
                cpu_work_us: 11_350,
                gpu_work_us: 16_900,
                thermal_headroom_x1000: 430,
                thermal_tier: 0,
                record_kind: RECORD_KIND_FRAME,
                pipeline_cache_hit_permille: 986,
                adpf_target_fps: 30,
                ..TelemetrySlot::default()
            },
        ];
        let json = format_export_json(&meta, &slots, 0);
        assert!(json.contains("\"schema_version\": \"1.0.0\""));
        assert!(json.contains("\"title_id\": \"544307D5\""));
        assert!(json.contains("\"frame_count\": 2"));
        assert!(json.contains("\"record_kind\": \"frame\""));

        let csv = format_export_csv(&slots);
        assert!(csv.starts_with("# schema_version=1.0.0\n"));
        assert_eq!(csv.lines().count(), 4);
    }

    #[test]
    fn concurrent_push_pop_and_latest_slot_is_race_free_under_miri() {
        use std::sync::Arc;
        let ring = Arc::new(TelemetryRing::new(8).expect("ring"));
        assert!(ring.latest_slot().is_none());

        let r_prod1 = Arc::clone(&ring);
        let r_prod2 = Arc::clone(&ring);
        let r_reader = Arc::clone(&ring);
        let t1 = std::thread::spawn(move || {
            for i in 1..=16u64 {
                let _ = r_prod1.push(TelemetrySlot {
                    timestamp_ns: i * 1000,
                    frame_index: i,
                    frame_time_us: 16_667,
                    ..TelemetrySlot::default()
                });
            }
        });
        let t2 = std::thread::spawn(move || {
            for i in 101..=116u64 {
                let _ = r_prod2.push(TelemetrySlot {
                    timestamp_ns: i * 1000,
                    frame_index: i,
                    frame_time_us: 33_333,
                    ..TelemetrySlot::default()
                });
            }
        });
        let t3 = std::thread::spawn(move || {
            let mut batch = [TelemetrySlot::default(); 4];
            for _ in 0..32 {
                let _ = r_reader.pop_batch(&mut batch);
                if let Some(latest) = r_reader.latest_slot() {
                    // Snapshot must never be torn between timestamp_ns and frame_index.
                    assert_eq!(latest.timestamp_ns, latest.frame_index * 1000);
                }
            }
        });
        t1.join().expect("p1");
        t2.join().expect("p2");
        t3.join().expect("reader");
        assert!(ring.latest_slot().is_some());
    }
}
