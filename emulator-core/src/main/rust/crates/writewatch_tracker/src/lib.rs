#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use core::ptr;
use core::sync::atomic::{AtomicPtr, AtomicU64, Ordering};
use page_size::host_page_size;

pub const STATUS_OK: i32 = 0;
pub const STATUS_INVALID_ARG: i32 = -1;
pub const STATUS_OUT_OF_MEMORY: i32 = -4;

/// Coalesced dirty guest address range returned by `xe_ww_drain_ranges`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct XeDirtyRange {
    pub guest_offset: u64,
    pub length_bytes: u64,
}

/// Lock-free atomic dirty-page bitmap parameterized by runtime host page size.
pub struct WriteWatchBitmap {
    page_size: usize,
    page_shift: u32,
    page_count: usize,
    words: Box<[AtomicU64]>,
    total_marks: AtomicU64,
}

impl WriteWatchBitmap {
    /// Creates a dirty bitmap covering `region_bytes` using `page_size::host_page_size()`.
    #[must_use]
    pub fn new(region_bytes: u64) -> Option<Self> {
        Self::with_page_size(region_bytes, host_page_size())
    }

    /// Creates a dirty bitmap covering `region_bytes` at an explicit power-of-two `page_size`.
    #[must_use]
    pub fn with_page_size(region_bytes: u64, page_size: usize) -> Option<Self> {
        if page_size == 0 || !page_size.is_power_of_two() || region_bytes == 0 {
            return None;
        }
        let ps_u64 = u64::try_from(page_size).ok()?;
        let pages_u64 = page_size::pages_for_bytes_with(region_bytes, ps_u64)?;
        let page_count = usize::try_from(pages_u64).ok()?;
        if page_count == 0 {
            return None;
        }
        let word_count = page_count.div_ceil(64);
        let mut words = Vec::with_capacity(word_count);
        for _ in 0..word_count {
            words.push(AtomicU64::new(0));
        }
        Some(Self {
            page_size,
            page_shift: page_size.trailing_zeros(),
            page_count,
            words: words.into_boxed_slice(),
            total_marks: AtomicU64::new(0),
        })
    }

    #[must_use]
    pub const fn page_size(&self) -> usize {
        self.page_size
    }

    #[must_use]
    pub const fn page_count(&self) -> usize {
        self.page_count
    }

    #[must_use]
    pub fn total_marks(&self) -> u64 {
        self.total_marks.load(Ordering::Relaxed)
    }

    /// Async-signal-safe, lock-free page mark by page index.
    #[must_use]
    pub fn mark_dirty(&self, page_idx: usize) -> bool {
        if page_idx >= self.page_count {
            return false;
        }
        let word = page_idx / 64;
        let bit = 1u64 << (page_idx % 64);
        self.words[word].fetch_or(bit, Ordering::Release);
        self.total_marks.fetch_add(1, Ordering::Relaxed);
        true
    }

    /// Async-signal-safe, lock-free page mark by guest byte offset.
    #[must_use]
    pub fn mark_dirty_offset(&self, guest_offset: u64) -> bool {
        let Ok(page_idx) = usize::try_from(guest_offset >> self.page_shift) else {
            return false;
        };
        self.mark_dirty(page_idx)
    }

    /// Atomically drains all dirty page indices into `out`.
    pub fn drain_dirty_pages(&self, out: &mut Vec<usize>) {
        out.clear();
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

    /// Lock-free atomic drain + contiguous range coalescing into caller-provided `out_ranges`.
    /// Returns the number of coalesced ranges written.
    pub fn drain_ranges(&self, out_ranges: &mut [XeDirtyRange]) -> usize {
        if out_ranges.is_empty() {
            return 0;
        }
        let ps_u64 = self.page_size as u64;
        let mut count = 0usize;
        let mut cur_start_page: Option<usize> = None;
        let mut cur_end_page: usize = 0;

        for (word_idx, atom) in self.words.iter().enumerate() {
            let mut bits = atom.swap(0, Ordering::AcqRel);
            while bits != 0 {
                let tz = bits.trailing_zeros() as usize;
                let page_idx = word_idx * 64 + tz;
                bits &= bits - 1;
                if page_idx >= self.page_count {
                    continue;
                }
                match cur_start_page {
                    Some(_start) if page_idx == cur_end_page => {
                        cur_end_page = page_idx + 1;
                    }
                    Some(start) => {
                        if count < out_ranges.len() {
                            out_ranges[count] = XeDirtyRange {
                                guest_offset: (start as u64) * ps_u64,
                                length_bytes: ((cur_end_page - start) as u64) * ps_u64,
                            };
                            count += 1;
                        }
                        cur_start_page = Some(page_idx);
                        cur_end_page = page_idx + 1;
                    }
                    None => {
                        cur_start_page = Some(page_idx);
                        cur_end_page = page_idx + 1;
                    }
                }
            }
        }

        if let Some(start) = cur_start_page {
            if count < out_ranges.len() {
                out_ranges[count] = XeDirtyRange {
                    guest_offset: (start as u64) * ps_u64,
                    length_bytes: ((cur_end_page - start) as u64) * ps_u64,
                };
                count += 1;
            }
        }
        count
    }
}

/// Fixed-capacity lock-free handle table (zero locks in async-signal-safe `xe_ww_mark_dirty`).
const MAX_HANDLES: usize = 64;
static HANDLE_SLOTS: [AtomicPtr<WriteWatchBitmap>; MAX_HANDLES] =
    [const { AtomicPtr::new(ptr::null_mut()) }; MAX_HANDLES];

fn lookup_bitmap(handle: usize) -> Option<&'static WriteWatchBitmap> {
    let idx = handle.checked_sub(1)?;
    if idx >= MAX_HANDLES {
        return None;
    }
    let ptr = HANDLE_SLOTS[idx].load(Ordering::Acquire).cast_const();
    if ptr.is_null() {
        return None;
    }
    // SAFETY: Non-null entries in HANDLE_SLOTS point to live Box<WriteWatchBitmap> until xe_ww_destroy.
    Some(unsafe { &*ptr })
}

/// FFI export: allocates an atomic dirty bitmap for `region_bytes` at runtime host page size.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_ww_create(region_bytes: u64, out_handle: *mut usize) -> i32 {
    if out_handle.is_null() || region_bytes == 0 {
        return STATUS_INVALID_ARG;
    }
    let Some(bitmap) = WriteWatchBitmap::new(region_bytes) else {
        return STATUS_OUT_OF_MEMORY;
    };
    let raw = Box::into_raw(Box::new(bitmap));
    for (idx, slot) in HANDLE_SLOTS.iter().enumerate() {
        if slot
            .compare_exchange(ptr::null_mut(), raw, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
        {
            // SAFETY: out_handle was checked non-null and is caller-owned.
            unsafe {
                *out_handle = idx + 1;
            }
            return STATUS_OK;
        }
    }
    // Table full: reclaim allocation to avoid leak.
    // SAFETY: raw was just created by Box::into_raw and never published.
    let _ = unsafe { Box::from_raw(raw) };
    STATUS_OUT_OF_MEMORY
}

/// FFI export: destroys a writewatch handle.
#[no_mangle]
pub extern "C" fn xe_ww_destroy(handle: usize) -> i32 {
    let Some(idx) = handle.checked_sub(1) else {
        return STATUS_INVALID_ARG;
    };
    if idx >= MAX_HANDLES {
        return STATUS_INVALID_ARG;
    }
    let raw = HANDLE_SLOTS[idx].swap(ptr::null_mut(), Ordering::AcqRel);
    if raw.is_null() {
        return STATUS_INVALID_ARG;
    }
    // SAFETY: raw was exclusively removed from HANDLE_SLOTS via atomic swap.
    let _ = unsafe { Box::from_raw(raw) };
    STATUS_OK
}

/// FFI export: async-signal-safe, lock-free mark of the host page containing `guest_offset`.
#[no_mangle]
pub extern "C" fn xe_ww_mark_dirty(handle: usize, guest_offset: u64) -> i32 {
    let Some(bm) = lookup_bitmap(handle) else {
        return STATUS_INVALID_ARG;
    };
    if bm.mark_dirty_offset(guest_offset) {
        STATUS_OK
    } else {
        STATUS_INVALID_ARG
    }
}

/// FFI export: atomically swaps dirty words to 0 and coalesces adjacent dirty pages into `out_ranges`.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_ww_drain_ranges(
    handle: usize,
    out_ranges: *mut XeDirtyRange,
    max_ranges: usize,
    out_count: *mut usize,
) -> i32 {
    if out_count.is_null() || (max_ranges > 0 && out_ranges.is_null()) {
        return STATUS_INVALID_ARG;
    }
    let Some(bm) = lookup_bitmap(handle) else {
        return STATUS_INVALID_ARG;
    };
    let slice = if max_ranges == 0 {
        &mut []
    } else {
        // SAFETY: out_ranges is non-null and caller guarantees capacity of max_ranges XeDirtyRange elements.
        unsafe { core::slice::from_raw_parts_mut(out_ranges, max_ranges) }
    };
    let n = bm.drain_ranges(slice);
    // SAFETY: out_count was checked non-null.
    unsafe {
        *out_count = n;
    }
    STATUS_OK
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    const PAGE_4K: usize = 1usize << 12;
    const PAGE_16K: usize = 16_384;
    const PAGE_64K: usize = 65_536;

    #[test]
    fn dirty_bitmap_concurrent_miri_safe() {
        let bm = Arc::new(WriteWatchBitmap::with_page_size(1_048_576, PAGE_16K).expect("valid"));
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

        let mut ranges = [XeDirtyRange::default(); 8];
        let n = bm.drain_ranges(&mut ranges);
        assert_eq!(n, 1);
        assert_eq!(
            ranges[0],
            XeDirtyRange {
                guest_offset: 0,
                length_bytes: 1_048_576,
            }
        );
    }

    #[test]
    fn parameterized_coalescing_across_4k_16k_64k() {
        for ps in [PAGE_4K, PAGE_16K, PAGE_64K] {
            let region = (ps as u64) * 160;
            let bm = WriteWatchBitmap::with_page_size(region, ps).expect("valid");
            // Mark contiguous run crossing a 64-bit word boundary (pages 62, 63, 64, 65)
            // plus a disjoint run (pages 100, 101).
            for p in [62u64, 63, 64, 65, 100, 101] {
                assert!(bm.mark_dirty_offset(p * (ps as u64) + 7));
            }
            let mut ranges = [XeDirtyRange::default(); 8];
            let n = bm.drain_ranges(&mut ranges);
            assert_eq!(n, 2);
            assert_eq!(
                ranges[0],
                XeDirtyRange {
                    guest_offset: 62 * (ps as u64),
                    length_bytes: 4 * (ps as u64),
                }
            );
            assert_eq!(
                ranges[1],
                XeDirtyRange {
                    guest_offset: 100 * (ps as u64),
                    length_bytes: 2 * (ps as u64),
                }
            );
            // Second drain must be empty.
            assert_eq!(bm.drain_ranges(&mut ranges), 0);
        }
    }

    #[test]
    fn ffi_handle_lifecycle_miri_safe() {
        let mut handle = 0usize;
        let ps = host_page_size() as u64;
        assert_eq!(xe_ww_create(ps * 8, &raw mut handle), STATUS_OK);
        assert_ne!(handle, 0);
        assert_eq!(xe_ww_mark_dirty(handle, ps * 2 + 16), STATUS_OK);
        assert_eq!(xe_ww_mark_dirty(handle, ps * 3 + 32), STATUS_OK);
        assert_eq!(xe_ww_mark_dirty(handle, ps * 99), STATUS_INVALID_ARG);

        let mut ranges = [XeDirtyRange::default(); 4];
        let mut count = 0usize;
        assert_eq!(
            xe_ww_drain_ranges(handle, ranges.as_mut_ptr(), ranges.len(), &raw mut count),
            STATUS_OK
        );
        assert_eq!(count, 1);
        assert_eq!(ranges[0].guest_offset, ps * 2);
        assert_eq!(ranges[0].length_bytes, ps * 2);
        assert_eq!(xe_ww_destroy(handle), STATUS_OK);
        assert_eq!(xe_ww_destroy(handle), STATUS_INVALID_ARG);
    }
}
