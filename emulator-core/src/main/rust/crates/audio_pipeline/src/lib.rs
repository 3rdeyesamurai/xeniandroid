#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use core::cell::UnsafeCell;
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

#[cfg(all(test, feature = "alloc_guard"))]
#[global_allocator]
static ALLOC_GUARD: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

pub const STATUS_OK: i32 = 0;
pub const STATUS_INVALID_ARG: i32 = -1;
pub const STATUS_NOT_INITIALIZED: i32 = -2;
pub const STATUS_RING_FULL: i32 = -14;
pub const STATUS_AUDIO_STREAM_DISCONNECTED: i32 = -16;

/// 5.1 to stereo downmix gains (`apu/conversion.h`): centre and surrounds at -3 dB, LFE at -6 dB.
const CENTRE_SURROUND_GAIN: f32 = core::f32::consts::FRAC_1_SQRT_2;
const LFE_GAIN: f32 = 0.5;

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

/// Maximum stereo ring capacity in frames (1 MiB frames = 2M f32 samples = 8 MiB) (`CR-M2`).
pub const MAX_RING_CAPACITY_FRAMES: usize = 1 << 20;

/// Wait-free SPSC PCM sample ring for real-time `AAudio` callback consumption, backed by
/// `rtrb`. The FFI may call either role from any thread, so each half sits behind a
/// compare-and-swap busy guard: a second caller of the same role gets `0` instead of racing
/// (`CR-M1`). Neither push nor pop allocates.
pub struct AudioSpscRing {
    producer: UnsafeCell<rtrb::Producer<f32>>,
    consumer: UnsafeCell<rtrb::Consumer<f32>>,
    capacity: usize,
    producer_busy: AtomicBool,
    consumer_busy: AtomicBool,
}

// SAFETY: `producer` is only touched while `producer_busy` is held and `consumer` only while
// `consumer_busy` is held (Acquire on take, Release on give back), so each half has one user at a
// time; rtrb's `Producer` and `Consumer` are `Send` and synchronise with each other internally.
unsafe impl Sync for AudioSpscRing {}

impl AudioSpscRing {
    /// Creates an SPSC ring with power-of-two `capacity_samples`.
    #[must_use]
    pub fn new(capacity_samples: usize) -> Option<Self> {
        if capacity_samples == 0 || !capacity_samples.is_power_of_two() {
            return None;
        }
        let (producer, consumer) = rtrb::RingBuffer::new(capacity_samples);
        Some(Self {
            producer: UnsafeCell::new(producer),
            consumer: UnsafeCell::new(consumer),
            capacity: capacity_samples,
            producer_busy: AtomicBool::new(false),
            consumer_busy: AtomicBool::new(false),
        })
    }

    #[must_use]
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    fn try_take(busy: &AtomicBool) -> bool {
        busy.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
    }

    /// Producer-only non-blocking push. Returns number of samples written (0 if another producer is active).
    pub fn push_slice(&self, samples: &[f32]) -> usize {
        if !Self::try_take(&self.producer_busy) {
            return 0;
        }
        // SAFETY: `producer_busy` was taken with Acquire above and is released with Release below, so this is the only reference to the producer.
        let producer = unsafe { &mut *self.producer.get() };
        let (pushed, _) = producer.push_partial_slice(samples);
        let n = pushed.len();
        self.producer_busy.store(false, Ordering::Release);
        n
    }

    /// Consumer-only RT-safe non-blocking pop. Returns number of samples read (0 if another consumer is active).
    pub fn pop_slice(&self, out: &mut [f32]) -> usize {
        if !Self::try_take(&self.consumer_busy) {
            return 0;
        }
        // SAFETY: `consumer_busy` was taken with Acquire above and is released with Release below, so this is the only reference to the consumer.
        let consumer = unsafe { &mut *self.consumer.get() };
        let (popped, _) = consumer.pop_partial_slice(out);
        let n = popped.len();
        self.consumer_busy.store(false, Ordering::Release);
        n
    }

    /// Samples ready to pop, or `None` if a pop is in flight. Never waits, so it cannot delay
    /// the consumer callback.
    #[must_use]
    pub fn available_samples(&self) -> Option<usize> {
        if !Self::try_take(&self.consumer_busy) {
            return None;
        }
        // SAFETY: `consumer_busy` is held (Acquire above, Release below), so no `&mut` to the consumer exists.
        let slots = unsafe { &*self.consumer.get() }.slots();
        self.consumer_busy.store(false, Ordering::Release);
        Some(slots)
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
    submitted_frames: AtomicU64,
    rendered_frames: AtomicU64,
}

impl AudioEngine {
    /// Creates an audio engine for `cfg`. Stereo output ring; 6-channel input downmixed on submit.
    #[must_use]
    pub fn new(cfg: XeAudioConfig) -> Option<Self> {
        if cfg.sample_rate_hz == 0
            || (cfg.channels != 2 && cfg.channels != 6)
            || (cfg.ring_capacity_frames as usize) > MAX_RING_CAPACITY_FRAMES
        {
            return None;
        }
        let frames = (cfg.ring_capacity_frames as usize)
            .max(64)
            .checked_next_power_of_two()?;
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
            submitted_frames: AtomicU64::new(0),
            rendered_frames: AtomicU64::new(0),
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

    /// Monotonic `(submitted, rendered)` frame counters: frames accepted into the ring and
    /// frames the output stream consumed from it.
    #[must_use]
    pub fn position(&self) -> (u64, u64) {
        (
            self.submitted_frames.load(Ordering::Acquire),
            self.rendered_frames.load(Ordering::Acquire),
        )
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
            let written_frames = self.ring.push_slice(&interleaved[..needed]) / 2;
            self.submitted_frames
                .fetch_add(written_frames as u64, Ordering::Release);
            return Ok(written_frames);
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
                let lfe = interleaved[base + 3];
                let sl = interleaved[base + 4];
                let sr = interleaved[base + 5];
                downmixed[i * 2] =
                    (fl + CENTRE_SURROUND_GAIN * (fc + sl) + LFE_GAIN * lfe).clamp(-1.0, 1.0);
                downmixed[i * 2 + 1] =
                    (fr + CENTRE_SURROUND_GAIN * (fc + sr) + LFE_GAIN * lfe).clamp(-1.0, 1.0);
            }
            let pushed = self.ring.push_slice(&downmixed[..batch * 2]) / 2;
            frames_written += pushed;
            if pushed < batch {
                break;
            }
            pos += batch;
        }
        self.submitted_frames
            .fetch_add(frames_written as u64, Ordering::Release);
        Ok(frames_written)
    }

    /// `[RT-SAFE]` Consumer callback filling stereo `out_stereo` (2 * frames).
    /// Applies master gain and a 2 ms linear fade-out on underrun (`FR-AUD-3`).
    pub fn render_stereo_callback(&self, out_stereo: &mut [f32]) {
        let gain = self.volume();
        let read = self.ring.pop_slice(out_stereo);
        self.rendered_frames
            .fetch_add((read / 2) as u64, Ordering::Release);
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

/// Lock-free global audio slot so `[RT-SAFE]` `xe_audio_render_stereo_f32` performs zero locks,
/// zero syscalls, and zero allocations (`CR-M2`). Lifecycle mutations (`xe_audio_init` /
/// `xe_audio_shutdown`) serialize on `AUDIO_LIFECYCLE_LOCK` and wait for `active_readers == 0`
/// before freeing the old `AudioEngine`.
static AUDIO_ENGINE_PTR: AtomicPtr<AudioEngine> = AtomicPtr::new(ptr::null_mut());
static AUDIO_ACTIVE_READERS: AtomicUsize = AtomicUsize::new(0);
static AUDIO_LIFECYCLE_LOCK: Mutex<()> = Mutex::new(());

struct AudioEngineGuard {
    ptr: *const AudioEngine,
}

impl AudioEngineGuard {
    fn as_ref(&self) -> &AudioEngine {
        // SAFETY: AUDIO_ACTIVE_READERS was incremented before AUDIO_ENGINE_PTR was loaded (SeqCst), preventing free until Drop.
        unsafe { &*self.ptr }
    }
}

impl Drop for AudioEngineGuard {
    fn drop(&mut self) {
        AUDIO_ACTIVE_READERS.fetch_sub(1, Ordering::Release);
    }
}

#[inline]
fn acquire_audio_engine() -> Option<AudioEngineGuard> {
    AUDIO_ACTIVE_READERS.fetch_add(1, Ordering::SeqCst);
    let ptr = AUDIO_ENGINE_PTR.load(Ordering::SeqCst).cast_const();
    if ptr.is_null() {
        AUDIO_ACTIVE_READERS.fetch_sub(1, Ordering::Release);
        return None;
    }
    Some(AudioEngineGuard { ptr })
}

fn swap_audio_engine(next: *mut AudioEngine) -> i32 {
    let Ok(_guard) = AUDIO_LIFECYCLE_LOCK.lock() else {
        if !next.is_null() {
            // SAFETY: next was created by Box::into_raw and never published.
            let _ = unsafe { Box::from_raw(next) };
        }
        return STATUS_NOT_INITIALIZED;
    };
    let prev = AUDIO_ENGINE_PTR.swap(next, Ordering::SeqCst);
    if !prev.is_null() {
        while AUDIO_ACTIVE_READERS.load(Ordering::SeqCst) != 0 {
            core::hint::spin_loop();
        }
        // SAFETY: prev was exclusively swapped out and all active readers have exited.
        let _ = unsafe { Box::from_raw(prev) };
    }
    STATUS_OK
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
    let raw = Box::into_raw(Box::new(engine));
    swap_audio_engine(raw)
}

/// FFI export: shuts down global audio pipeline after quiescing active RT callbacks.
#[no_mangle]
pub extern "C" fn xe_audio_shutdown() -> i32 {
    swap_audio_engine(ptr::null_mut())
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
    let Some(guard) = acquire_audio_engine() else {
        return STATUS_NOT_INITIALIZED;
    };
    let engine = guard.as_ref();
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
            if w32 < frame_count {
                STATUS_RING_FULL
            } else {
                STATUS_OK
            }
        }
        Err(status) => status,
    }
}

/// FFI export: reads the monotonic submitted and rendered frame counters since `xe_audio_init`.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_audio_get_position(
    out_submitted_frames: *mut u64,
    out_rendered_frames: *mut u64,
) -> i32 {
    if out_submitted_frames.is_null() || out_rendered_frames.is_null() {
        return STATUS_INVALID_ARG;
    }
    let Some(guard) = acquire_audio_engine() else {
        return STATUS_NOT_INITIALIZED;
    };
    let (submitted, rendered) = guard.as_ref().position();
    // SAFETY: both out pointers were checked non-null and point to caller-owned u64 values.
    unsafe {
        *out_submitted_frames = submitted;
        *out_rendered_frames = rendered;
    }
    STATUS_OK
}

/// FFI export: atomically updates master gain in `[0.0, 1.0]`.
#[no_mangle]
pub extern "C" fn xe_audio_set_volume(volume: f32) -> i32 {
    let Some(guard) = acquire_audio_engine() else {
        return STATUS_NOT_INITIALIZED;
    };
    guard.as_ref().set_volume(volume);
    STATUS_OK
}

/// FFI export: reads audio underrun/mode stats snapshot.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_audio_get_stats(out_stats: *mut XeAudioStats) -> i32 {
    if out_stats.is_null() {
        return STATUS_INVALID_ARG;
    }
    let Some(guard) = acquire_audio_engine() else {
        return STATUS_NOT_INITIALIZED;
    };
    // SAFETY: out_stats was checked non-null.
    unsafe {
        *out_stats = guard.as_ref().stats();
    }
    STATUS_OK
}

/// FFI export: `[RT-SAFE]` `AAudio` data callback drain into interleaved stereo f32 buffer.
/// Lock-free (zero mutexes / `RwLocks` / heap allocations).
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_audio_render_stereo_f32(out_stereo: *mut f32, frame_count: u32) -> i32 {
    if frame_count > 0 && out_stereo.is_null() {
        return STATUS_INVALID_ARG;
    }
    let Some(guard) = acquire_audio_engine() else {
        return STATUS_NOT_INITIALIZED;
    };
    let samples = (frame_count as usize).saturating_mul(2);
    if samples > 0 {
        // SAFETY: out_stereo is non-null and caller guarantees frame_count * 2 writable f32 samples.
        let slice = unsafe { core::slice::from_raw_parts_mut(out_stereo, samples) };
        guard.as_ref().render_stereo_callback(slice);
    }
    STATUS_OK
}

/// FFI export: flags audio stream as disconnected from `AAudio` error callback.
#[no_mangle]
pub extern "C" fn xe_audio_mark_disconnected() -> i32 {
    let Some(guard) = acquire_audio_engine() else {
        return STATUS_NOT_INITIALIZED;
    };
    guard.as_ref().mark_disconnected();
    STATUS_AUDIO_STREAM_DISCONNECTED
}

/// FFI export: records `AAudio` stream open/rebuild exclusivity & low-latency flags.
#[no_mangle]
pub extern "C" fn xe_audio_mark_rebuilt(is_exclusive: u8, is_low_latency: u8) -> i32 {
    let Some(guard) = acquire_audio_engine() else {
        return STATUS_NOT_INITIALIZED;
    };
    guard
        .as_ref()
        .mark_rebuilt(is_exclusive != 0, is_low_latency != 0);
    STATUS_OK
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    /// Serializes tests that swap the process-global audio engine.
    static GLOBAL_ENGINE_TEST_LOCK: Mutex<()> = Mutex::new(());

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

    #[test]
    fn partial_submit_reports_ring_full_and_counters_track_frames() {
        let _serial = GLOBAL_ENGINE_TEST_LOCK.lock().expect("test lock");
        let cfg = XeAudioConfig {
            ring_capacity_frames: 64,
            ..XeAudioConfig::default()
        };
        assert_eq!(xe_audio_init(&raw const cfg), STATUS_OK);
        let pcm = [0.5f32; 200];
        let mut written = 0u32;
        // 100 frames into a 64-frame ring: 64 accepted, the rest dropped.
        assert_eq!(
            xe_audio_submit_f32(pcm.as_ptr(), 100, &raw mut written),
            STATUS_RING_FULL
        );
        assert_eq!(written, 64);
        assert_eq!(
            xe_audio_submit_f32(pcm.as_ptr(), 0, &raw mut written),
            STATUS_OK
        );

        let (mut submitted, mut rendered) = (0u64, 0u64);
        assert_eq!(
            xe_audio_get_position(&raw mut submitted, &raw mut rendered),
            STATUS_OK
        );
        assert_eq!((submitted, rendered), (64, 0));

        let mut out = [0.0f32; 80];
        assert_eq!(xe_audio_render_stereo_f32(out.as_mut_ptr(), 40), STATUS_OK);
        assert_eq!(
            xe_audio_get_position(&raw mut submitted, &raw mut rendered),
            STATUS_OK
        );
        assert_eq!((submitted, rendered), (64, 40));
        assert_eq!(
            xe_audio_get_position(core::ptr::null_mut(), &raw mut rendered),
            STATUS_INVALID_ARG
        );
        assert_eq!(xe_audio_shutdown(), STATUS_OK);
    }

    #[test]
    fn six_channel_submit_downmixes_with_lfe_and_surround_gains() {
        let cfg = XeAudioConfig {
            channels: 6,
            ring_capacity_frames: 64,
            ..XeAudioConfig::default()
        };
        let engine = AudioEngine::new(cfg).expect("engine");
        // Frames: FL, FR, FC, LFE, SL, SR.
        let pcm = [
            0.1, 0.2, 0.3, 0.4, 0.5, 0.2, // mixed
            0.0, 0.0, 0.0, 1.0, 0.0, 0.0, // LFE only
            0.9, 0.0, 0.9, 0.0, 0.9, 0.0, // clips on the left
        ];
        assert_eq!(engine.submit_interleaved(&pcm, 3), Ok(3));
        let mut out = [0.0f32; 6];
        engine.render_stereo_callback(&mut out);
        let k = core::f32::consts::FRAC_1_SQRT_2;
        let expect = [
            0.1 + k * 0.3 + k * 0.5 + 0.5 * 0.4,
            0.2 + k * 0.3 + k * 0.2 + 0.5 * 0.4,
            0.5,
            0.5,
            1.0,
            k * 0.9,
        ];
        for (got, want) in out.iter().zip(expect) {
            assert!((got - want).abs() < 1e-4, "{out:?} vs {expect:?}");
        }
    }

    #[test]
    fn ring_capacity_full_and_empty_semantics() {
        assert!(AudioSpscRing::new(0).is_none());
        assert!(AudioSpscRing::new(96).is_none());
        let ring = AudioSpscRing::new(64).expect("pow2");
        assert_eq!(ring.capacity(), 64);
        let mut out = [0.0f32; 8];
        assert_eq!(ring.pop_slice(&mut out), 0);
        assert_eq!(ring.push_slice(&[0.5; 100]), 64);
        assert_eq!(ring.available_samples(), Some(64));
        assert_eq!(ring.push_slice(&[0.5; 1]), 0);
        assert_eq!(ring.pop_slice(&mut out), 8);
        assert_eq!(ring.available_samples(), Some(56));
        assert_eq!(ring.push_slice(&[0.25; 10]), 8);

        assert!(AudioSpscRing::try_take(&ring.consumer_busy));
        assert_eq!(ring.available_samples(), None);
        ring.consumer_busy.store(false, Ordering::Release);
        assert_eq!(ring.available_samples(), Some(64));
    }

    #[cfg(feature = "alloc_guard")]
    #[test]
    fn callback_render_and_downmix_submit_do_not_allocate() {
        let stereo = AudioEngine::new(XeAudioConfig {
            ring_capacity_frames: 512,
            ..XeAudioConfig::default()
        })
        .expect("stereo engine");
        let pcm = [0.25f32; 2 * 256];
        assert_eq!(stereo.submit_interleaved(&pcm, 256), Ok(256));
        let mut period = [0.0f32; 2 * 192];
        assert_no_alloc::assert_no_alloc(|| stereo.render_stereo_callback(&mut period));
        assert!(period.iter().all(|&s| (s - 0.25).abs() < 1e-6));

        let surround = AudioEngine::new(XeAudioConfig {
            channels: 6,
            ring_capacity_frames: 512,
            ..XeAudioConfig::default()
        })
        .expect("5.1 engine");
        let block = [0.1f32; 6 * 256];
        let written = assert_no_alloc::assert_no_alloc(|| surround.submit_interleaved(&block, 256));
        assert_eq!(written, Ok(256));
    }

    #[cfg(feature = "alloc_guard")]
    #[test]
    fn ffi_render_through_underrun_fade_does_not_allocate() {
        let _serial = GLOBAL_ENGINE_TEST_LOCK.lock().expect("test lock");
        let cfg = XeAudioConfig {
            ring_capacity_frames: 256,
            ..XeAudioConfig::default()
        };
        assert_eq!(xe_audio_init(&raw const cfg), STATUS_OK);
        let pcm = [0.5f32; 2 * 4];
        let mut written = 0u32;
        let mut out = [1.0f32; 2 * 192];
        let (submit_rc, render_rc) = assert_no_alloc::assert_no_alloc(|| {
            let submit_rc = xe_audio_submit_f32(pcm.as_ptr(), 4, &raw mut written);
            // 192 frames requested with 4 queued: the rest is the underrun fade branch.
            let render_rc = xe_audio_render_stereo_f32(out.as_mut_ptr(), 192);
            (submit_rc, render_rc)
        });
        assert_eq!((submit_rc, render_rc, written), (STATUS_OK, STATUS_OK, 4));
        assert!(out[..8].iter().all(|&s| s > 0.0));
        assert!(out[out.len() - 2..].iter().all(|&s| s.abs() < 1e-6));
        let mut stats = XeAudioStats::default();
        assert_eq!(xe_audio_get_stats(&raw mut stats), STATUS_OK);
        assert_eq!(stats.underrun_count, 1);
        assert_eq!(xe_audio_shutdown(), STATUS_OK);
    }

    #[test]
    fn audio_engine_rejects_excessive_ring_capacity() {
        let cfg = XeAudioConfig {
            sample_rate_hz: 48_000,
            channels: 2,
            ring_capacity_frames: u32::try_from(MAX_RING_CAPACITY_FRAMES).expect("u32") + 1,
            pump_period_num_us: 16_000,
            pump_period_den_us: 3,
        };
        assert!(AudioEngine::new(cfg).is_none());
    }

    #[test]
    fn lock_free_rt_callback_and_concurrent_shutdown_is_ub_free_under_miri() {
        let _serial = GLOBAL_ENGINE_TEST_LOCK.lock().expect("test lock");
        let cfg = XeAudioConfig {
            sample_rate_hz: 48_000,
            channels: 2,
            ring_capacity_frames: 256,
            pump_period_num_us: 16_000,
            pump_period_den_us: 3,
        };
        assert_eq!(xe_audio_init(&raw const cfg), STATUS_OK);
        let t_render = std::thread::spawn(|| {
            let mut out = [0.0f32; 32];
            for _ in 0..16 {
                let rc = xe_audio_render_stereo_f32(out.as_mut_ptr(), 16);
                assert!(rc == STATUS_OK || rc == STATUS_NOT_INITIALIZED);
            }
        });
        let t_submit = std::thread::spawn(|| {
            let pcm = [0.25f32; 32];
            let mut written = 0u32;
            for _ in 0..16 {
                let rc = xe_audio_submit_f32(pcm.as_ptr(), 16, &raw mut written);
                assert!(rc == STATUS_OK || rc == STATUS_NOT_INITIALIZED || rc == STATUS_RING_FULL);
            }
        });
        assert_eq!(xe_audio_shutdown(), STATUS_OK);
        t_render.join().expect("render thread");
        t_submit.join().expect("submit thread");
    }
}
