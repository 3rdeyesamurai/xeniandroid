#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use core::ptr;
use core::sync::atomic::{AtomicPtr, AtomicU64, Ordering};
use page_size::host_page_size;

#[cfg(all(test, feature = "alloc_guard"))]
#[global_allocator]
static ALLOC_GUARD: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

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

    /// Bytes the bitmap covers from offset 0: page count times page size (saturating).
    #[must_use]
    pub fn covered_bytes(&self) -> u64 {
        let pages = u64::try_from(self.page_count).unwrap_or(u64::MAX);
        let page = u64::try_from(self.page_size).unwrap_or(u64::MAX);
        pages.saturating_mul(page)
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
    /// Returns the number of coalesced ranges written. Any dirty pages past `out_ranges` capacity
    /// are preserved (never cleared) for subsequent drains (`CR-M5`).
    pub fn drain_ranges(&self, out_ranges: &mut [XeDirtyRange]) -> usize {
        if out_ranges.is_empty() {
            return 0;
        }
        let ps_u64 = self.page_size as u64;
        let mut count = 0usize;
        let mut cur_start_page: Option<usize> = None;
        let mut cur_end_page: usize = 0;

        for (word_idx, atom) in self.words.iter().enumerate() {
            if count == out_ranges.len() {
                break;
            }
            let mut bits = atom.swap(0, Ordering::AcqRel);
            while bits != 0 {
                let tz = bits.trailing_zeros() as usize;
                let page_idx = word_idx * 64 + tz;
                let remaining_after = bits & (bits - 1);
                if page_idx >= self.page_count {
                    bits = remaining_after;
                    continue;
                }
                match cur_start_page {
                    Some(_start) if page_idx == cur_end_page => {
                        cur_end_page = page_idx + 1;
                        bits = remaining_after;
                    }
                    Some(start) => {
                        out_ranges[count] = XeDirtyRange {
                            guest_offset: (start as u64) * ps_u64,
                            length_bytes: ((cur_end_page - start) as u64) * ps_u64,
                        };
                        count += 1;
                        if count == out_ranges.len() {
                            // Restore this un-emitted bit and all remaining bits in this word.
                            let restore_mask = (1u64 << tz) | remaining_after;
                            atom.fetch_or(restore_mask, Ordering::Release);
                            cur_start_page = None;
                            break;
                        }
                        cur_start_page = Some(page_idx);
                        cur_end_page = page_idx + 1;
                        bits = remaining_after;
                    }
                    None => {
                        cur_start_page = Some(page_idx);
                        cur_end_page = page_idx + 1;
                        bits = remaining_after;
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

/// Fixed-capacity lock-free handle slot with quiescent active-reader reclamation (`CR-M5`).
/// Zero locks in async-signal-safe `xe_ww_mark_dirty`; `xe_ww_destroy` waits for all
/// active readers/signal handlers to exit before freeing the allocation.
/// `generation` is bumped by every destroy, so a handle minted before a slot was reused no longer
/// resolves to it.
struct HandleSlot {
    ptr: AtomicPtr<WriteWatchBitmap>,
    active_readers: core::sync::atomic::AtomicUsize,
    generation: core::sync::atomic::AtomicUsize,
}

impl HandleSlot {
    const fn new() -> Self {
        Self {
            ptr: AtomicPtr::new(ptr::null_mut()),
            active_readers: core::sync::atomic::AtomicUsize::new(0),
            generation: core::sync::atomic::AtomicUsize::new(0),
        }
    }
}

struct BitmapGuard {
    slot: &'static HandleSlot,
    ptr: *const WriteWatchBitmap,
}

impl BitmapGuard {
    fn as_ref(&self) -> &WriteWatchBitmap {
        // SAFETY: active_readers was incremented before ptr was loaded non-null (SeqCst), preventing free until Drop.
        unsafe { &*self.ptr }
    }
}

impl Drop for BitmapGuard {
    fn drop(&mut self) {
        self.slot.active_readers.fetch_sub(1, Ordering::Release);
    }
}

const MAX_HANDLES: usize = 64;
static HANDLE_SLOTS: [HandleSlot; MAX_HANDLES] = [const { HandleSlot::new() }; MAX_HANDLES];

/// Handle layout: low `HANDLE_INDEX_BITS` hold `slot index + 1` (never 0), the rest hold the
/// slot generation modulo `HANDLE_GENERATION_MASK + 1`.
const HANDLE_INDEX_BITS: u32 = 8;
const HANDLE_INDEX_MASK: usize = (1 << HANDLE_INDEX_BITS) - 1;
const HANDLE_GENERATION_MASK: usize = usize::MAX >> HANDLE_INDEX_BITS;
const _: () = assert!(MAX_HANDLES <= HANDLE_INDEX_MASK);

const fn encode_handle(idx: usize, generation: usize) -> usize {
    ((generation & HANDLE_GENERATION_MASK) << HANDLE_INDEX_BITS) | (idx + 1)
}

fn decode_handle(handle: usize) -> Option<(&'static HandleSlot, usize)> {
    let idx = (handle & HANDLE_INDEX_MASK).checked_sub(1)?;
    Some((HANDLE_SLOTS.get(idx)?, handle >> HANDLE_INDEX_BITS))
}

fn acquire_bitmap(handle: usize) -> Option<BitmapGuard> {
    let (slot, generation) = decode_handle(handle)?;
    // SeqCst pair with xe_ww_destroy's generation bump + ptr.swap(null, SeqCst) + active_readers.load(SeqCst).
    slot.active_readers.fetch_add(1, Ordering::SeqCst);
    let ptr = slot.ptr.load(Ordering::SeqCst).cast_const();
    if ptr.is_null() || slot.generation.load(Ordering::SeqCst) != generation {
        slot.active_readers.fetch_sub(1, Ordering::Release);
        return None;
    }
    Some(BitmapGuard { slot, ptr })
}

/// Control-plane lookup of the bytes covered by a live handle's bitmap; `None` for an unknown or
/// destroyed handle. Takes the same reader guard as `xe_ww_mark_dirty`.
#[must_use]
pub fn handle_covered_bytes(handle: usize) -> Option<u64> {
    acquire_bitmap(handle).map(|guard| guard.as_ref().covered_bytes())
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
            .ptr
            .compare_exchange(ptr::null_mut(), raw, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
        {
            // Read after the CAS: the destroy that emptied this slot bumped it before its swap.
            let generation = slot.generation.load(Ordering::SeqCst);
            // SAFETY: out_handle was checked non-null and is caller-owned.
            unsafe {
                *out_handle = encode_handle(idx, generation);
            }
            return STATUS_OK;
        }
    }
    // Table full: reclaim allocation to avoid leak.
    // SAFETY: raw was just created by Box::into_raw and never published.
    let _ = unsafe { Box::from_raw(raw) };
    STATUS_OUT_OF_MEMORY
}

/// FFI export: destroys a writewatch handle after waiting for active readers/handlers to quiesce.
#[no_mangle]
pub extern "C" fn xe_ww_destroy(handle: usize) -> i32 {
    let Some((slot, generation)) = decode_handle(handle) else {
        return STATUS_INVALID_ARG;
    };
    if slot.ptr.load(Ordering::SeqCst).is_null()
        || slot
            .generation
            .compare_exchange(
                generation,
                generation.wrapping_add(1) & HANDLE_GENERATION_MASK,
                Ordering::SeqCst,
                Ordering::SeqCst,
            )
            .is_err()
    {
        return STATUS_INVALID_ARG;
    }
    let raw = slot.ptr.swap(ptr::null_mut(), Ordering::SeqCst);
    if raw.is_null() {
        return STATUS_INVALID_ARG;
    }
    // Wait for any in-flight acquire_bitmap() readers to drop before reclaiming raw.
    while slot.active_readers.load(Ordering::SeqCst) != 0 {
        core::hint::spin_loop();
    }
    // SAFETY: raw was exclusively removed from HANDLE_SLOTS and all active readers have exited.
    let _ = unsafe { Box::from_raw(raw) };
    STATUS_OK
}

/// FFI export: async-signal-safe, lock-free mark of the host page containing `guest_offset`.
#[no_mangle]
pub extern "C" fn xe_ww_mark_dirty(handle: usize, guest_offset: u64) -> i32 {
    let Some(guard) = acquire_bitmap(handle) else {
        return STATUS_INVALID_ARG;
    };
    if guard.as_ref().mark_dirty_offset(guest_offset) {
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
    let Some(guard) = acquire_bitmap(handle) else {
        return STATUS_INVALID_ARG;
    };
    let bm = guard.as_ref();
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

    #[test]
    fn drain_ranges_preserves_overflow_pages_across_calls() {
        let ps = page_size::host_page_size() as u64;
        let bm = WriteWatchBitmap::new(ps * 200).expect("bitmap");
        // Mark 4 non-contiguous ranges spanning multiple 64-bit words:
        // [0..2), [5..6), [65..67), [130..131)
        assert!(bm.mark_dirty_offset(0));
        assert!(bm.mark_dirty_offset(ps));
        assert!(bm.mark_dirty_offset(ps * 5));
        assert!(bm.mark_dirty_offset(ps * 65));
        assert!(bm.mark_dirty_offset(ps * 66));
        assert!(bm.mark_dirty_offset(ps * 130));

        // Drain with capacity 2 -> must emit first 2 ranges and preserve the rest.
        let mut buf = [XeDirtyRange::default(); 2];
        let n1 = bm.drain_ranges(&mut buf);
        assert_eq!(n1, 2);
        assert_eq!(buf[0].guest_offset, 0);
        assert_eq!(buf[0].length_bytes, ps * 2);
        assert_eq!(buf[1].guest_offset, ps * 5);
        assert_eq!(buf[1].length_bytes, ps);

        // Second drain with capacity 1 -> must emit [65..67) and preserve [130..131).
        let mut buf2 = [XeDirtyRange::default(); 1];
        let n2 = bm.drain_ranges(&mut buf2);
        assert_eq!(n2, 1);
        assert_eq!(buf2[0].guest_offset, ps * 65);
        assert_eq!(buf2[0].length_bytes, ps * 2);

        // Third drain -> must emit [130..131) and leave bitmap empty.
        let mut buf3 = [XeDirtyRange::default(); 4];
        let n3 = bm.drain_ranges(&mut buf3);
        assert_eq!(n3, 1);
        assert_eq!(buf3[0].guest_offset, ps * 130);
        assert_eq!(buf3[0].length_bytes, ps);

        assert_eq!(bm.drain_ranges(&mut buf3), 0);
    }

    #[test]
    fn concurrent_mark_and_destroy_is_uaf_free_under_miri() {
        let ps = page_size::host_page_size() as u64;
        let mut handle = 0usize;
        assert_eq!(xe_ww_create(ps * 32, &raw mut handle), STATUS_OK);

        let t = std::thread::spawn(move || {
            for i in 0..32u64 {
                let rc = xe_ww_mark_dirty(handle, i * ps);
                assert!(rc == STATUS_OK || rc == STATUS_INVALID_ARG);
            }
        });
        // Destroy concurrently with the marking thread.
        assert_eq!(xe_ww_destroy(handle), STATUS_OK);
        t.join().expect("marker thread");
        assert_eq!(xe_ww_mark_dirty(handle, 0), STATUS_INVALID_ARG);
    }

    #[test]
    fn covered_bytes_rounds_up_to_whole_pages_and_tracks_handle_lifetime() {
        let bm = WriteWatchBitmap::with_page_size(PAGE_16K as u64 * 3 + 1, PAGE_16K).expect("bm");
        assert_eq!(bm.covered_bytes(), PAGE_16K as u64 * 4);

        let ps = host_page_size() as u64;
        let mut handle = 0usize;
        assert_eq!(xe_ww_create(ps * 5, &raw mut handle), STATUS_OK);
        assert_eq!(handle_covered_bytes(handle), Some(ps * 5));
        assert_eq!(xe_ww_destroy(handle), STATUS_OK);
        assert_eq!(handle_covered_bytes(handle), None);
        assert_eq!(handle_covered_bytes(0), None);
        assert_eq!(handle_covered_bytes(MAX_HANDLES + 1), None);
    }

    #[test]
    fn reused_slot_gets_a_new_generation_and_stale_handles_stay_dead() {
        assert_eq!(encode_handle(0, 0), 1);
        assert_eq!(encode_handle(MAX_HANDLES - 1, 0), MAX_HANDLES);
        assert_ne!(encode_handle(0, HANDLE_GENERATION_MASK), 0);
        assert_eq!(
            encode_handle(3, HANDLE_GENERATION_MASK + 1),
            encode_handle(3, 0)
        );
        assert!(decode_handle(usize::MAX).is_none());

        let ps = host_page_size() as u64;
        let mut old = 0usize;
        assert_eq!(xe_ww_create(ps * 16, &raw mut old), STATUS_OK);
        let slot_idx = (old & HANDLE_INDEX_MASK) - 1;
        assert_eq!(xe_ww_destroy(old), STATUS_OK);

        // Other tests share the slot table, so retry until this slot is the one handed back.
        let mut held = Vec::new();
        let new = loop {
            let mut h = 0usize;
            if xe_ww_create(ps, &raw mut h) != STATUS_OK {
                break None;
            }
            if (h & HANDLE_INDEX_MASK) - 1 == slot_idx {
                break Some(h);
            }
            held.push(h);
        };
        for h in held {
            assert_eq!(xe_ww_destroy(h), STATUS_OK);
        }
        let new = new.expect("slot held by a concurrent test until the table filled");
        assert_ne!(new, old);
        assert_eq!(handle_covered_bytes(old), None);
        assert_eq!(handle_covered_bytes(new), Some(ps));
        assert_eq!(xe_ww_mark_dirty(old, 0), STATUS_INVALID_ARG);
        assert_eq!(xe_ww_destroy(old), STATUS_INVALID_ARG);
        assert_eq!(xe_ww_destroy(new), STATUS_OK);
    }

    #[cfg(feature = "alloc_guard")]
    #[test]
    fn mark_and_drain_into_caller_buffer_do_not_allocate() {
        let ps = host_page_size() as u64;
        let bm = WriteWatchBitmap::new(ps * 200).expect("bitmap");
        let mut ranges = [XeDirtyRange::default(); 8];
        let n = assert_no_alloc::assert_no_alloc(|| {
            for page in [0u64, 1, 2, 63, 64, 130] {
                assert!(bm.mark_dirty_offset(page * ps + 1));
            }
            bm.drain_ranges(&mut ranges)
        });
        assert_eq!(n, 3);
        assert_eq!(ranges[1].guest_offset, ps * 63);
        assert_eq!(ranges[1].length_bytes, ps * 2);
    }
}
