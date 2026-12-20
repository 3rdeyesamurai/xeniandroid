#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use core::sync::atomic::{AtomicU64, Ordering};

/// Lock-free dirty-page bitmap parameterized by host page size (16 KiB on Fold 7).
pub struct WriteWatchBitmap {
    words: Box<[AtomicU64]>,
    page_count: usize,
    page_size_bytes: usize,
}

impl WriteWatchBitmap {
    /// Creates a bitmap covering `region_bytes` using `page_size_bytes` stride.
    #[must_use]
    pub fn with_page_size(region_bytes: usize, page_size_bytes: usize) -> Option<Self> {
        let aligned = page_size::align_up_with_page_size(region_bytes, page_size_bytes)?;
        let page_count = aligned / page_size_bytes;
        let word_count = page_count.div_ceil(64);
        let mut words = Vec::with_capacity(word_count);
        for _ in 0..word_count {
            words.push(AtomicU64::new(0));
        }
        Some(Self {
            words: words.into_boxed_slice(),
            page_count,
            page_size_bytes,
        })
    }

    /// Creates a bitmap using the runtime `page_size::host_page_size()`.
    #[must_use]
    pub fn new(region_bytes: usize) -> Option<Self> {
        Self::with_page_size(region_bytes, page_size::host_page_size())
    }

    #[must_use]
    pub fn page_count(&self) -> usize {
        self.page_count
    }

    #[must_use]
    pub fn page_size_bytes(&self) -> usize {
        self.page_size_bytes
    }

    /// Marks the page at `page_index` dirty. Returns `false` if out of bounds.
    #[must_use]
    pub fn mark_dirty(&self, page_index: usize) -> bool {
        if page_index >= self.page_count {
            return false;
        }
        let word = page_index / 64;
        let bit = page_index % 64;
        self.words[word].fetch_or(1u64 << bit, Ordering::Release);
        true
    }

    /// Atomically drains all dirty page indices into `out`, clearing their bits.
    pub fn drain_dirty_pages(&self, out: &mut Vec<usize>) {
        for (word_idx, atom) in self.words.iter().enumerate() {
            let mut bits = atom.swap(0, Ordering::AcqRel);
            while bits != 0 {
                let tz = bits.trailing_zeros() as usize;
                let page_idx = word_idx * 64 + tz;
                if page_idx < self.page_count {
                    out.push(page_idx);
                }
                bits &= bits - 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn dirty_bitmap_concurrent_miri_safe() {
        // 1 MiB region at 16 KiB pages = 64 pages
        let bm = Arc::new(WriteWatchBitmap::with_page_size(1_048_576, 16_384).expect("valid"));
        assert_eq!(bm.page_count(), 64);

        let bm1 = Arc::clone(&bm);
        let t1 = thread::spawn(move || {
            for p in (0..64).step_by(2) {
                assert!(bm1.mark_dirty(p));
            }
        });
        let bm2 = Arc::clone(&bm);
        let t2 = thread::spawn(move || {
            for p in (1..64).step_by(2) {
                assert!(bm2.mark_dirty(p));
            }
        });
        t1.join().expect("t1");
        t2.join().expect("t2");

        let mut dirty = Vec::new();
        bm.drain_dirty_pages(&mut dirty);
        assert_eq!(dirty.len(), 64);

        let mut second = Vec::new();
        bm.drain_dirty_pages(&mut second);
        assert!(second.is_empty());
    }
}
