#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use core::cell::UnsafeCell;
use core::mem::{align_of, offset_of, size_of};
use core::sync::atomic::{AtomicU64, Ordering};

/// Magic bytes `"XETL"` (little-endian `0x5845_544C`).
pub const TELEMETRY_MAGIC: u32 = 0x5845_544C;
pub const SCHEMA_VERSION_MAJOR: u16 = 1;
pub const SCHEMA_VERSION_MINOR: u16 = 0;
/// Default ring capacity: `2^12` slots (256 KiB total at 64 bytes/slot).
pub const DEFAULT_CAPACITY_SLOTS: usize = 1 << 12;

/// `TelemetrySlot::flags` bitmask constants matching `telemetry_ring.schema.json`.
pub const FLAG_THERMAL_MODE: u8 = 1 << 0;
pub const FLAG_SYSMEM_FALLBACK: u8 = 1 << 1;
pub const FLAG_HUD_ON: u8 = 1 << 2;

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThermalTier {
    Cool = 0,
    Warm = 1,
    Throttled = 2,
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordKind {
    Frame = 1,
    Thermal = 2,
    Audio = 3,
    Cache = 4,
}

/// Cache-line-aligned lock-free SPSC telemetry ring header (`contracts/telemetry_ring.md`).
#[repr(C, align(64))]
#[allow(clippy::pub_underscore_fields)]
pub struct TelemetryRingHeader {
    pub magic: u32,
    pub version_major: u16,
    pub version_minor: u16,
    pub capacity_slots: u32,
    pub slot_size_bytes: u32,
    pub _pad0: [u8; 48],

    // Cache line 1: Producer-owned cursor
    pub write_seq: AtomicU64,
    pub dropped_records: AtomicU64,
    pub _pad1: [u8; 48],

    // Cache line 2: Consumer-owned cursor
    pub read_seq: AtomicU64,
    pub _pad2: [u8; 56],
}

/// Fixed 64-byte little-endian telemetry slot (`contracts/telemetry_ring.schema.json`).
#[repr(C, align(64))]
#[allow(clippy::pub_underscore_fields)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

impl Default for TelemetrySlot {
    fn default() -> Self {
        Self {
            timestamp_ns: 0,
            frame_index: 0,
            frame_time_us: 0,
            cpu_work_us: 0,
            gpu_work_us: 0,
            thermal_headroom_x1000: 0,
            thermal_tier: ThermalTier::Cool as u8,
            record_kind: RecordKind::Frame as u8,
            gmem_loads: 0,
            gmem_stores: 0,
            fbo_switches: 0,
            shader_stalls: 0,
            audio_underruns_delta: 0,
            io_read_stalls_delta: 0,
            jit_cache_used_kib: 0,
            pipeline_cache_hit_permille: 0,
            adpf_target_fps: 60,
            flags: 0,
            _reserved: [0u8; 12],
        }
    }
}

// Compile-time wire-parity assertions (shared contract with Data & AI).
const _: () = assert!(size_of::<TelemetryRingHeader>() == 192);
const _: () = assert!(align_of::<TelemetryRingHeader>() == 64);
const _: () = assert!(offset_of!(TelemetryRingHeader, write_seq) == 64);
const _: () = assert!(offset_of!(TelemetryRingHeader, dropped_records) == 72);
const _: () = assert!(offset_of!(TelemetryRingHeader, read_seq) == 128);

const _: () = assert!(size_of::<TelemetrySlot>() == 64);
const _: () = assert!(align_of::<TelemetrySlot>() == 64);
const _: () = assert!(offset_of!(TelemetrySlot, timestamp_ns) == 0);
const _: () = assert!(offset_of!(TelemetrySlot, frame_index) == 8);
const _: () = assert!(offset_of!(TelemetrySlot, frame_time_us) == 16);
const _: () = assert!(offset_of!(TelemetrySlot, thermal_headroom_x1000) == 28);
const _: () = assert!(offset_of!(TelemetrySlot, thermal_tier) == 30);
const _: () = assert!(offset_of!(TelemetrySlot, record_kind) == 31);
const _: () = assert!(offset_of!(TelemetrySlot, gmem_loads) == 32);
const _: () = assert!(offset_of!(TelemetrySlot, jit_cache_used_kib) == 44);
const _: () = assert!(offset_of!(TelemetrySlot, pipeline_cache_hit_permille) == 48);
const _: () = assert!(offset_of!(TelemetrySlot, adpf_target_fps) == 50);
const _: () = assert!(offset_of!(TelemetrySlot, flags) == 51);
const _: () = assert!(offset_of!(TelemetrySlot, _reserved) == 52);

/// Lock-free single-producer, single-consumer telemetry ring buffer.
pub struct TelemetryRing {
    header: TelemetryRingHeader,
    slots: Box<[UnsafeCell<TelemetrySlot>]>,
}

// SAFETY: SPSC protocol synchronizes slot access via Acquire/Release on write_seq and read_seq.
unsafe impl Sync for TelemetryRing {}

impl TelemetryRing {
    /// Creates a new ring buffer with power-of-two `capacity_slots`.
    #[must_use]
    pub fn new(capacity_slots: usize) -> Option<Self> {
        if capacity_slots == 0 || !capacity_slots.is_power_of_two() {
            return None;
        }
        let cap_u32 = u32::try_from(capacity_slots).ok()?;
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
                _pad0: [0u8; 48],
                write_seq: AtomicU64::new(0),
                dropped_records: AtomicU64::new(0),
                _pad1: [0u8; 48],
                read_seq: AtomicU64::new(0),
                _pad2: [0u8; 56],
            },
            slots: slots.into_boxed_slice(),
        })
    }

    #[must_use]
    pub fn header(&self) -> &TelemetryRingHeader {
        &self.header
    }

    #[must_use]
    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    #[must_use]
    pub fn dropped_records(&self) -> u64 {
        self.header.dropped_records.load(Ordering::Relaxed)
    }

    /// Producer-only non-blocking push. Returns `false` and increments `dropped_records` when full.
    pub fn push(&self, slot: TelemetrySlot) -> bool {
        let cap = self.slots.len() as u64;
        let w = self.header.write_seq.load(Ordering::Relaxed);
        let r = self.header.read_seq.load(Ordering::Acquire);
        if w.wrapping_sub(r) >= cap {
            self.header.dropped_records.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        let mask = self.slots.len() - 1;
        #[allow(clippy::cast_possible_truncation)]
        let idx = (w as usize) & mask;
        // SAFETY: Producer exclusively owns slots[idx] until write_seq is published with Release.
        unsafe {
            *self.slots[idx].get() = slot;
        }
        self.header
            .write_seq
            .store(w.wrapping_add(1), Ordering::Release);
        true
    }

    /// Consumer-only non-blocking batch pop. Returns the number of slots written into `out`.
    pub fn pop_batch(&self, out: &mut [TelemetrySlot]) -> usize {
        if out.is_empty() {
            return 0;
        }
        let r = self.header.read_seq.load(Ordering::Relaxed);
        let w = self.header.write_seq.load(Ordering::Acquire);
        let available = w.wrapping_sub(r);
        #[allow(clippy::cast_possible_truncation)]
        let count = usize::min(available as usize, out.len());
        let mask = self.slots.len() - 1;
        for (i, dst) in out.iter_mut().take(count).enumerate() {
            #[allow(clippy::cast_possible_truncation)]
            let idx = (r.wrapping_add(i as u64) as usize) & mask;
            // SAFETY: Consumer exclusively reads slots[idx] after Acquire load of write_seq.
            *dst = unsafe { *self.slots[idx].get() };
        }
        if count > 0 {
            self.header
                .read_seq
                .store(r.wrapping_add(count as u64), Ordering::Release);
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn push_pop_wraparound_and_drop() {
        let ring = TelemetryRing::new(4).expect("power of two capacity");
        assert_eq!(ring.header().magic, TELEMETRY_MAGIC);
        assert_eq!(ring.capacity(), 4);

        for i in 0..4u64 {
            let slot = TelemetrySlot {
                frame_index: i,
                flags: FLAG_THERMAL_MODE | FLAG_HUD_ON,
                ..TelemetrySlot::default()
            };
            assert!(ring.push(slot));
        }
        assert!(!ring.push(TelemetrySlot::default()));
        assert_eq!(ring.dropped_records(), 1);

        let mut buf = [TelemetrySlot::default(); 2];
        assert_eq!(ring.pop_batch(&mut buf), 2);
        assert_eq!(buf[0].frame_index, 0);
        assert_eq!(buf[1].frame_index, 1);
        assert_eq!(buf[0].flags, FLAG_THERMAL_MODE | FLAG_HUD_ON);

        // Wrap around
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
}
