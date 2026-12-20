#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicUsize, Ordering};

/// XMA2 frame period numerator/denominator: `16000 / 3` us (~5.333 ms).
pub const XMA2_FRAME_NUMERATOR_US: u32 = 16_000;
pub const XMA2_FRAME_DENOMINATOR: u32 = 3;

/// Lock-free SPSC PCM sample ring buffer for real-time AAudio/Oboe callback consumption.
pub struct AudioSpscRing {
    buf: Box<[UnsafeCell<f32>]>,
    mask: usize,
    write_idx: AtomicUsize,
    read_idx: AtomicUsize,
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
            write_idx: AtomicUsize::new(0),
            read_idx: AtomicUsize::new(0),
        })
    }

    /// Producer-only non-blocking push. Returns number of samples written.
    pub fn push_slice(&self, samples: &[f32]) -> usize {
        let w = self.write_idx.load(Ordering::Relaxed);
        let r = self.read_idx.load(Ordering::Acquire);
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
            self.write_idx.store(w.wrapping_add(n), Ordering::Release);
        }
        n
    }

    /// Consumer-only RT-safe non-blocking pop. Returns number of samples read.
    pub fn pop_slice(&self, out: &mut [f32]) -> usize {
        let r = self.read_idx.load(Ordering::Relaxed);
        let w = self.write_idx.load(Ordering::Acquire);
        let avail = w.wrapping_sub(r);
        let n = usize::min(avail, out.len());
        for (i, dst) in out.iter_mut().take(n).enumerate() {
            let idx = r.wrapping_add(i) & self.mask;
            // SAFETY: Consumer exclusively reads slots in [r, r + n) after Acquire load.
            *dst = unsafe { *self.buf[idx].get() };
        }
        if n > 0 {
            self.read_idx.store(r.wrapping_add(n), Ordering::Release);
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn spsc_audio_ring_miri_safe() {
        let ring = Arc::new(AudioSpscRing::new(16).expect("power of two"));
        let producer = Arc::clone(&ring);
        let handle = thread::spawn(move || {
            let mut sent = 0usize;
            while sent < 64 {
                let v = f32::from(u16::try_from(sent).expect("fits u16"));
                let chunk = [v, v + 1.0];
                let n = producer.push_slice(&chunk);
                sent += n;
                if n == 0 {
                    thread::yield_now();
                }
            }
        });

        let mut received = Vec::with_capacity(64);
        let mut out = [0.0f32; 4];
        while received.len() < 64 {
            let n = ring.pop_slice(&mut out);
            received.extend_from_slice(&out[..n]);
            if n == 0 {
                thread::yield_now();
            }
        }
        handle.join().expect("join");
        assert_eq!(received.len(), 64);
        assert!((received[0] - 0.0).abs() < f32::EPSILON);
    }
}
