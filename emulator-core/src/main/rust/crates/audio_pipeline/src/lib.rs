#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{OnceLock, RwLock};

pub const STATUS_OK: i32 = 0;
pub const STATUS_INVALID_ARG: i32 = -1;
pub const STATUS_NOT_INITIALIZED: i32 = -2;
pub const STATUS_RING_FULL: i32 = -14;
pub const STATUS_AUDIO_STREAM_DISCONNECTED: i32 = -16;

/// XMA2 frame period numerator/denominator: `16000 / 3` us (~5.333 ms).
pub const XMA2_FRAME_NUMERATOR_US: u32 = 16_000;
pub const XMA2_FRAME_DENOMINATOR: u32 = 3;

/// Configuration passed to `xe_audio_init`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XeAudioConfig {
    pub sample_rate_hz: u32,
    pub channels: u32,
    pub ring_capacity_frames: u32,
    pub pump_period_num_us: u32,
    pub pump_period_den_us: u32,
}

impl Default for XeAudioConfig {
    fn default() -> Self {
        Self {
            sample_rate_hz: 48_000,
            channels: 2,
            ring_capacity_frames: 1 << 12,
            pump_period_num_us: XMA2_FRAME_NUMERATOR_US,
            pump_period_den_us: XMA2_FRAME_DENOMINATOR,
        }
    }
}

/// Snapshot of audio underrun and stream-mode stats for `telemetry_ring` & HUD.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::pub_underscore_fields)]
pub struct XeAudioStats {
    pub underrun_count: u64,
    pub rebuild_count: u64,
    pub is_exclusive: u8,
    pub is_low_latency: u8,
    pub _pad: [u8; 6],
}

#[repr(align(64))]
struct CachePaddedUsize(AtomicUsize);

/// Lock-free SPSC PCM sample ring buffer for real-time AAudio/Oboe callback consumption.
pub struct AudioSpscRing {
    buf: Box<[UnsafeCell<f32>]>,
    mask: usize,
    write_idx: CachePaddedUsize,
    read_idx: CachePaddedUsize,
}

// SAFETY: SPSC protocol synchronizes reads/writes via Acquire/Release on write_idx and read_idx.
unsafe impl Sync for AudioSpscRing {}

impl AudioSpscRing {
    /// Creates an SPSC ring with power-of-two `capacity_samples`.
    #[must_use]
    pub fn new(capacity_samples: usize) -> Option<Self> {
        if capacity_samples == 0 || !capacity_samples.is_power_of_two() {
            return None;
        }
        let mut buf = Vec::with_capacity(capacity_samples);
        for _ in 0..capacity_samples {
            buf.push(UnsafeCell::new(0.0));
        }
        Some(Self {
            buf: buf.into_boxed_slice(),
            mask: capacity_samples - 1,
            write_idx: CachePaddedUsize(AtomicUsize::new(0)),
            read_idx: CachePaddedUsize(AtomicUsize::new(0)),
        })
    }

    #[must_use]
    pub fn capacity(&self) -> usize {
        self.buf.len()
    }

    /// Producer-only non-blocking push. Returns number of samples written.
    pub fn push_slice(&self, samples: &[f32]) -> usize {
        let w = self.write_idx.0.load(Ordering::Relaxed);
        let r = self.read_idx.0.load(Ordering::Acquire);
        let free = self.buf.len().saturating_sub(w.wrapping_sub(r));
        let n = usize::min(free, samples.len());
        for (i, &sample) in samples.iter().take(n).enumerate() {
            let idx = w.wrapping_add(i) & self.mask;
            // SAFETY: Producer exclusively owns slots in [w, w + n) prior to Release store.
            unsafe {
                *self.buf[idx].get() = sample;
            }
        }
        if n > 0 {
            self.write_idx.0.store(w.wrapping_add(n), Ordering::Release);
        }
        n
    }

    /// Consumer-only RT-safe non-blocking pop. Returns number of samples read.
    pub fn pop_slice(&self, out: &mut [f32]) -> usize {
        let r = self.read_idx.0.load(Ordering::Relaxed);
        let w = self.write_idx.0.load(Ordering::Acquire);
        let avail = w.wrapping_sub(r);
        let n = usize::min(avail, out.len());
        for (i, dst) in out.iter_mut().take(n).enumerate() {
            let idx = r.wrapping_add(i) & self.mask;
            // SAFETY: Consumer exclusively reads slots in [r, r + n) after Acquire load.
            *dst = unsafe { *self.buf[idx].get() };
        }
        if n > 0 {
            self.read_idx.0.store(r.wrapping_add(n), Ordering::Release);
        }
        n
    }

    #[must_use]
    pub fn available_samples(&self) -> usize {
        let w = self.write_idx.0.load(Ordering::Acquire);
        let r = self.read_idx.0.load(Ordering::Acquire);
        w.wrapping_sub(r)
    }
}

/// Real-time audio engine state wrapping `AudioSpscRing`, master gain, and 2 ms underrun fade.
pub struct AudioEngine {
    cfg: XeAudioConfig,
    ring: AudioSpscRing,
    volume_bits: AtomicU32,
    underrun_count: AtomicU64,
    rebuild_count: AtomicU64,
    disconnected: AtomicBool,
    is_exclusive: AtomicBool,
    is_low_latency: AtomicBool,
    last_l_bits: AtomicU32,
    last_r_bits: AtomicU32,
}

impl AudioEngine {
    /// Creates an audio engine for `cfg`. Stereo output ring; 6-channel input downmixed on submit.
    #[must_use]
    pub fn new(cfg: XeAudioConfig) -> Option<Self> {
        if cfg.sample_rate_hz == 0 || (cfg.channels != 2 && cfg.channels != 6) {
            return None;
        }
        let frames = (cfg.ring_capacity_frames as usize)
            .next_power_of_two()
            .max(64);
        let cap_samples = frames.checked_mul(2)?;
        let ring = AudioSpscRing::new(cap_samples)?;
        Some(Self {
            cfg,
            ring,
            volume_bits: AtomicU32::new(1.0f32.to_bits()),
            underrun_count: AtomicU64::new(0),
            rebuild_count: AtomicU64::new(0),
            disconnected: AtomicBool::new(false),
            is_exclusive: AtomicBool::new(true),
            is_low_latency: AtomicBool::new(true),
            last_l_bits: AtomicU32::new(0),
            last_r_bits: AtomicU32::new(0),
        })
    }

    pub fn set_volume(&self, volume: f32) {
        let clamped = if volume.is_nan() {
            0.0
        } else {
            volume.clamp(0.0, 1.0)
        };
        self.volume_bits.store(clamped.to_bits(), Ordering::Relaxed);
    }

    #[must_use]
    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume_bits.load(Ordering::Relaxed))
    }

    pub fn mark_disconnected(&self) {
        self.disconnected.store(true, Ordering::Release);
    }

    pub fn mark_rebuilt(&self, exclusive: bool, low_latency: bool) {
        self.is_exclusive.store(exclusive, Ordering::Relaxed);
        self.is_low_latency.store(low_latency, Ordering::Relaxed);
        self.rebuild_count.fetch_add(1, Ordering::Relaxed);
        self.disconnected.store(false, Ordering::Release);
    }

    /// Producer submit of interleaved PCM frames (2ch or 6ch downmixed to stereo). Returns frames written.
    #[allow(clippy::similar_names, clippy::missing_errors_doc)]
    pub fn submit_interleaved(
        &self,
        interleaved: &[f32],
        frame_count: usize,
    ) -> Result<usize, i32> {
        if self.disconnected.load(Ordering::Acquire) {
            return Err(STATUS_AUDIO_STREAM_DISCONNECTED);
        }
        let ch = self.cfg.channels as usize;
        let needed = frame_count.saturating_mul(ch);
        if interleaved.len() < needed {
            return Err(STATUS_INVALID_ARG);
        }
        if ch == 2 {
            let written_samples = self.ring.push_slice(&interleaved[..needed]);
            return Ok(written_samples / 2);
        }
        // 5.1 (6ch: FL, FR, FC, LFE, SL, SR) -> stereo downmix without heap alloc (stack chunking).
        let mut downmixed = [0.0f32; 128];
        let mut frames_written = 0usize;
        let mut pos = 0usize;
        while pos < frame_count {
            let batch = usize::min(frame_count - pos, downmixed.len() / 2);
            for i in 0..batch {
                let base = (pos + i) * 6;
                let fl = interleaved[base];
                let fr = interleaved[base + 1];
                let fc = interleaved[base + 2];
                let sl = interleaved[base + 4];
                let sr = interleaved[base + 5];
                downmixed[i * 2] = (fl + 0.707 * fc + 0.5 * sl).clamp(-1.0, 1.0);
                downmixed[i * 2 + 1] = (fr + 0.707 * fc + 0.5 * sr).clamp(-1.0, 1.0);
            }
            let pushed = self.ring.push_slice(&downmixed[..batch * 2]) / 2;
            frames_written += pushed;
            if pushed < batch {
                break;
            }
            pos += batch;
        }
        Ok(frames_written)
    }

    /// `[RT-SAFE]` Consumer callback filling stereo `out_stereo` (2 * frames).
    /// Applies master gain and a 2 ms linear fade-out on underrun (`FR-AUD-3`).
    pub fn render_stereo_callback(&self, out_stereo: &mut [f32]) {
        let gain = self.volume();
        let read = self.ring.pop_slice(out_stereo);
        for s in &mut out_stereo[..read] {
            *s *= gain;
        }
        if read >= 2 {
            self.last_l_bits
                .store(out_stereo[read - 2].to_bits(), Ordering::Relaxed);
            self.last_r_bits
                .store(out_stereo[read - 1].to_bits(), Ordering::Relaxed);
        }
        if read < out_stereo.len() {
            self.underrun_count.fetch_add(1, Ordering::Relaxed);
            let start_l = f32::from_bits(self.last_l_bits.load(Ordering::Relaxed));
            let start_r = f32::from_bits(self.last_r_bits.load(Ordering::Relaxed));
            // 2 ms linear fade-out: (sample_rate_hz * 2) / 1000 frames (96 frames at 48 kHz).
            let fade_frames = ((self.cfg.sample_rate_hz as usize) * 2 / 1000).max(1);
            let missing_frames = (out_stereo.len() - read) / 2;
            for f in 0..missing_frames {
                #[allow(clippy::cast_precision_loss)]
                let alpha = if f < fade_frames {
                    1.0 - ((f + 1) as f32 / fade_frames as f32)
                } else {
                    0.0
                };
                let idx = read + f * 2;
                if idx + 1 < out_stereo.len() {
                    out_stereo[idx] = start_l * alpha;
                    out_stereo[idx + 1] = start_r * alpha;
                }
            }
            if missing_frames >= fade_frames {
                self.last_l_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
                self.last_r_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
            }
        }
    }

    #[must_use]
    pub fn stats(&self) -> XeAudioStats {
        XeAudioStats {
            underrun_count: self.underrun_count.load(Ordering::Relaxed),
            rebuild_count: self.rebuild_count.load(Ordering::Relaxed),
            is_exclusive: u8::from(self.is_exclusive.load(Ordering::Relaxed)),
            is_low_latency: u8::from(self.is_low_latency.load(Ordering::Relaxed)),
            _pad: [0; 6],
        }
    }
}

static GLOBAL_AUDIO: OnceLock<RwLock<Option<AudioEngine>>> = OnceLock::new();

fn audio_slot() -> &'static RwLock<Option<AudioEngine>> {
    GLOBAL_AUDIO.get_or_init(|| RwLock::new(None))
}

/// FFI export: initializes global audio pipeline.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_audio_init(cfg: *const XeAudioConfig) -> i32 {
    if cfg.is_null() {
        return STATUS_INVALID_ARG;
    }
    // SAFETY: cfg was checked non-null and points to caller-owned XeAudioConfig.
    let c = unsafe { *cfg };
    let Some(engine) = AudioEngine::new(c) else {
        return STATUS_INVALID_ARG;
    };
    let Ok(mut guard) = audio_slot().write() else {
        return STATUS_NOT_INITIALIZED;
    };
    *guard = Some(engine);
    STATUS_OK
}

/// FFI export: shuts down global audio pipeline.
#[no_mangle]
pub extern "C" fn xe_audio_shutdown() -> i32 {
    let Ok(mut guard) = audio_slot().write() else {
        return STATUS_NOT_INITIALIZED;
    };
    *guard = None;
    STATUS_OK
}

/// FFI export: lock-free RT-safe producer submit from XMA2.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_audio_submit_f32(
    interleaved_pcm: *const f32,
    frame_count: u32,
    out_written_frames: *mut u32,
) -> i32 {
    if out_written_frames.is_null() || (frame_count > 0 && interleaved_pcm.is_null()) {
        return STATUS_INVALID_ARG;
    }
    let Ok(guard) = audio_slot().read() else {
        return STATUS_NOT_INITIALIZED;
    };
    let Some(engine) = guard.as_ref() else {
        return STATUS_NOT_INITIALIZED;
    };
    let sample_len = (frame_count as usize).saturating_mul(engine.cfg.channels as usize);
    let slice = if sample_len == 0 {
        &[]
    } else {
        // SAFETY: interleaved_pcm is non-null and caller guarantees frame_count * channels f32 values.
        unsafe { core::slice::from_raw_parts(interleaved_pcm, sample_len) }
    };
    match engine.submit_interleaved(slice, frame_count as usize) {
        Ok(written) => {
            #[allow(clippy::cast_possible_truncation)]
            let w32 = written as u32;
            // SAFETY: out_written_frames was checked non-null.
            unsafe {
                *out_written_frames = w32;
            }
            if frame_count > 0 && w32 == 0 {
                STATUS_RING_FULL
            } else {
                STATUS_OK
            }
        }
        Err(status) => status,
    }
}

/// FFI export: atomically updates master gain in `[0.0, 1.0]`.
#[no_mangle]
pub extern "C" fn xe_audio_set_volume(volume: f32) -> i32 {
    let Ok(guard) = audio_slot().read() else {
        return STATUS_NOT_INITIALIZED;
    };
    let Some(engine) = guard.as_ref() else {
        return STATUS_NOT_INITIALIZED;
    };
    engine.set_volume(volume);
    STATUS_OK
}

/// FFI export: reads audio underrun/mode stats snapshot.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_audio_get_stats(out_stats: *mut XeAudioStats) -> i32 {
    if out_stats.is_null() {
        return STATUS_INVALID_ARG;
    }
    let Ok(guard) = audio_slot().read() else {
        return STATUS_NOT_INITIALIZED;
    };
    let Some(engine) = guard.as_ref() else {
        return STATUS_NOT_INITIALIZED;
    };
    // SAFETY: out_stats was checked non-null.
    unsafe {
        *out_stats = engine.stats();
    }
    STATUS_OK
}

/// FFI export: `[RT-SAFE]` `AAudio` data callback drain into interleaved stereo f32 buffer.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_audio_render_stereo_f32(out_stereo: *mut f32, frame_count: u32) -> i32 {
    if frame_count > 0 && out_stereo.is_null() {
        return STATUS_INVALID_ARG;
    }
    let Ok(guard) = audio_slot().read() else {
        return STATUS_NOT_INITIALIZED;
    };
    let Some(engine) = guard.as_ref() else {
        return STATUS_NOT_INITIALIZED;
    };
    let samples = (frame_count as usize).saturating_mul(2);
    if samples > 0 {
        // SAFETY: out_stereo is non-null and caller guarantees frame_count * 2 writable f32 samples.
        let slice = unsafe { core::slice::from_raw_parts_mut(out_stereo, samples) };
        engine.render_stereo_callback(slice);
    }
    STATUS_OK
}

/// FFI export: flags audio stream as disconnected from `AAudio` error callback.
#[no_mangle]
pub extern "C" fn xe_audio_mark_disconnected() -> i32 {
    let Ok(guard) = audio_slot().read() else {
        return STATUS_NOT_INITIALIZED;
    };
    let Some(engine) = guard.as_ref() else {
        return STATUS_NOT_INITIALIZED;
    };
    engine.mark_disconnected();
    STATUS_AUDIO_STREAM_DISCONNECTED
}

/// FFI export: records `AAudio` stream open/rebuild exclusivity & low-latency flags.
#[no_mangle]
pub extern "C" fn xe_audio_mark_rebuilt(is_exclusive: u8, is_low_latency: u8) -> i32 {
    let Ok(guard) = audio_slot().read() else {
        return STATUS_NOT_INITIALIZED;
    };
    let Some(engine) = guard.as_ref() else {
        return STATUS_NOT_INITIALIZED;
    };
    engine.mark_rebuilt(is_exclusive != 0, is_low_latency != 0);
    STATUS_OK
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn spsc_concurrent_transfer_miri_safe() {
        let ring = Arc::new(AudioSpscRing::new(64).expect("pow2"));
        let prod = Arc::clone(&ring);
        let total = 256usize;

        let t = thread::spawn(move || {
            let mut sent = 0usize;
            let mut chunk = [0.0f32; 16];
            while sent < total {
                let n = usize::min(chunk.len(), total - sent);
                for (i, slot) in chunk.iter_mut().take(n).enumerate() {
                    #[allow(clippy::cast_precision_loss)]
                    {
                        *slot = (sent + i) as f32;
                    }
                }
                let w = prod.push_slice(&chunk[..n]);
                sent += w;
                if w == 0 {
                    thread::yield_now();
                }
            }
        });

        let mut received = Vec::with_capacity(total);
        let mut out = [0.0f32; 12];
        while received.len() < total {
            let r = ring.pop_slice(&mut out);
            received.extend_from_slice(&out[..r]);
            if r == 0 {
                thread::yield_now();
            }
        }
        t.join().expect("producer");
        assert_eq!(received.len(), total);
        for (i, &v) in received.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let expected = i as f32;
            assert!((v - expected).abs() < f32::EPSILON);
        }
    }

    #[test]
    fn underrun_applies_2ms_linear_fade_and_tracks_stats() {
        let engine = AudioEngine::new(XeAudioConfig {
            sample_rate_hz: 48_000,
            channels: 2,
            ring_capacity_frames: 256,
            ..XeAudioConfig::default()
        })
        .expect("engine");
        engine.set_volume(0.5);
        // Push 2 stereo frames of 1.0 (becomes 0.5 after volume).
        assert_eq!(engine.submit_interleaved(&[1.0, 1.0, 1.0, 1.0], 2), Ok(2));

        // Request 128 stereo frames (256 samples): 2 frames real + 126 frames underrun fade.
        let mut out = [0.0f32; 256];
        engine.render_stereo_callback(&mut out);
        assert!((out[0] - 0.5).abs() < 1e-6);
        assert!((out[2] - 0.5).abs() < 1e-6);
        // Mid-fade must be strictly between 0 and 0.5; past 96 frames (2 ms @ 48 kHz) must be 0.0.
        assert!(out[4] < 0.5 && out[4] > 0.0);
        assert!((out[4 + 96 * 2]).abs() < 1e-6);
        assert_eq!(engine.stats().underrun_count, 1);

        // Route disconnect & rebuild tracking.
        engine.mark_disconnected();
        assert_eq!(
            engine.submit_interleaved(&[0.0, 0.0], 1),
            Err(STATUS_AUDIO_STREAM_DISCONNECTED)
        );
        engine.mark_rebuilt(true, true);
        assert_eq!(engine.stats().rebuild_count, 1);
    }
}
