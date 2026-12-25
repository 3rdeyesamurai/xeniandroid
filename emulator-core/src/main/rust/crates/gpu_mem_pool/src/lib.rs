//! Bookkeeping-only GPU allocation binning (ADR-0005 amendment 1, `docs/architecture/perf-60fps.md`
//! rows A-2, A-5, A-7, A-8).
//!
//! Library-only: no production caller, no FFI export. It owns no memory (no `VkDeviceMemory`, no
//! `mmap`, no `madvise`); it hands out offsets and indices that a caller maps onto memory it owns.
#![forbid(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use std::collections::VecDeque;

use slotmap::SlotMap;

// ---------------------------------------------------------------------------
// G-1: offset allocation
// ---------------------------------------------------------------------------

pub use offset_allocator::{
    Allocation as OffsetAlloc, Allocator as OffsetAllocator, StorageReport,
};

// ---------------------------------------------------------------------------
// G-2: texture cache (generational handles, intrusive LRU, timeline-gated retirement)
// ---------------------------------------------------------------------------

slotmap::new_key_type! {
    /// Generational handle; a handle whose entry was removed never resolves again.
    pub struct TexHandle;
}

/// One cached texture. `vram_slice` belongs to the cache while the entry lives; callers must not
/// free a copy of it.
#[derive(Clone, Copy)]
pub struct CachedTexture {
    pub guest_addr: u32,
    pub vram_slice: OffsetAlloc,
    pub last_used_timeline: u64,
    lru_prev: Option<TexHandle>,
    lru_next: Option<TexHandle>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheError {
    Full,
    RetireQueueFull,
    UnknownHandle,
}

/// Largest accepted `max_entries`: keeps `4 * max_entries + 1` below `offset-allocator`'s
/// `u32::MAX - 1` node limit, which it enforces with a panic.
pub const MAX_CACHE_ENTRIES: u32 = (u32::MAX - 3) / 4;

/// Texture cache whose per-frame operations never allocate: the slot map, the allocator's node
/// pool and the retire queue are sized in [`ZeroAllocTextureCache::new`] and never grow.
pub struct ZeroAllocTextureCache {
    entries: SlotMap<TexHandle, CachedTexture>,
    vram: OffsetAllocator,
    vram_units: u32,
    max_entries: usize,
    retire_capacity: usize,
    lru_head: Option<TexHandle>,
    lru_tail: Option<TexHandle>,
    /// Slices waiting for the GPU timeline; tags never decrease from front to back.
    pending_retire: VecDeque<(u64, OffsetAlloc)>,
}

impl ZeroAllocTextureCache {
    /// Reserves everything up front: a slot map for `max_entries`, an allocator over `vram_units`
    /// with `4 * max_entries + 1` nodes, and a retire queue of `2 * max_entries`.
    ///
    /// `max_entries` is clamped to `1..=MAX_CACHE_ENTRIES` (`offset-allocator` panics outside it).
    #[must_use]
    pub fn new(vram_units: u32, max_entries: u32) -> Self {
        let max_entries = max_entries.clamp(1, MAX_CACHE_ENTRIES);
        let entries = max_entries as usize;
        Self {
            entries: SlotMap::with_capacity_and_key(entries),
            vram: OffsetAllocator::with_max_allocs(vram_units, 4 * max_entries + 1),
            vram_units,
            max_entries: entries,
            retire_capacity: 2 * entries,
            lru_head: None,
            lru_tail: None,
            pending_retire: VecDeque::with_capacity(2 * entries),
        }
    }

    /// Frees retired slices whose timeline is `<= completed_timeline`, then allocates `units`,
    /// evicting LRU tail entries whose last use is `<= completed_timeline` until it fits.
    ///
    /// Returns `None` (never panics) for `units == 0`, for `units` larger than the whole pool,
    /// when the LRU tail is still in flight, or when nothing fits after evicting every idle entry.
    /// `offset-allocator` rounds a request up to its bin size (at most 12.5% more), so a free
    /// region of exactly `units` can be too small.
    pub fn allocate_slice(&mut self, units: u32, completed_timeline: u64) -> Option<OffsetAlloc> {
        self.reclaim(completed_timeline);
        if units == 0 || units > self.vram_units {
            return None;
        }
        loop {
            if let Some(slice) = self.vram.allocate(units) {
                return Some(slice);
            }
            let victim = self.lru_tail?;
            if self.entries.get(victim)?.last_used_timeline > completed_timeline {
                return None;
            }
            self.unlink(victim);
            let evicted = self.entries.remove(victim)?;
            self.vram.free(evicted.vram_slice);
        }
    }

    /// Moves `slice` into the cache at the LRU head.
    ///
    /// # Errors
    /// `Err((CacheError::Full, slice))` when `max_entries` entries are live; the slice is handed
    /// back so the caller can [`free_slice`](Self::free_slice) it.
    pub fn insert(
        &mut self,
        guest_addr: u32,
        slice: OffsetAlloc,
        timeline: u64,
    ) -> Result<TexHandle, (CacheError, OffsetAlloc)> {
        if self.entries.len() >= self.max_entries {
            return Err((CacheError::Full, slice));
        }
        let handle = self.entries.insert(CachedTexture {
            guest_addr,
            vram_slice: slice,
            last_used_timeline: timeline,
            lru_prev: None,
            lru_next: None,
        });
        self.push_front(handle);
        Ok(handle)
    }

    #[must_use]
    pub fn get(&self, h: TexHandle) -> Option<&CachedTexture> {
        self.entries.get(h)
    }

    /// Moves `h` to the LRU head and records `timeline` (the recorded value never decreases, so a
    /// stale timeline cannot make an in-flight entry evictable). Returns `false` for a stale handle.
    pub fn touch(&mut self, h: TexHandle, timeline: u64) -> bool {
        let Some(entry) = self.entries.get_mut(h) else {
            return false;
        };
        entry.last_used_timeline = entry.last_used_timeline.max(timeline);
        if self.lru_head != Some(h) {
            self.unlink(h);
            self.push_front(h);
        }
        true
    }

    /// Unlinks and removes the entry. Its slice goes to the retire queue and is freed by a later
    /// [`allocate_slice`](Self::allocate_slice) or [`reclaim`](Self::reclaim) once the GPU has
    /// passed its tag. The tag is the largest of `last_use_timeline`, the entry's own last use and
    /// the newest queued tag, so the queue stays ordered and a slice is never freed early.
    ///
    /// # Errors
    /// `UnknownHandle` for a stale handle; `RetireQueueFull` when the queue holds `2 * max_entries`
    /// slices, in which case the entry stays in place. The queue never grows.
    pub fn retire(&mut self, h: TexHandle, last_use_timeline: u64) -> Result<(), CacheError> {
        let Some(entry) = self.entries.get(h) else {
            return Err(CacheError::UnknownHandle);
        };
        if self.pending_retire.len() >= self.retire_capacity {
            return Err(CacheError::RetireQueueFull);
        }
        let newest = self.pending_retire.back().map_or(0, |&(t, _)| t);
        let tag = last_use_timeline.max(entry.last_used_timeline).max(newest);
        self.unlink(h);
        let Some(removed) = self.entries.remove(h) else {
            return Err(CacheError::UnknownHandle);
        };
        self.pending_retire.push_back((tag, removed.vram_slice));
        Ok(())
    }

    /// Frees every retired slice whose tag is `<= completed_timeline`; returns how many.
    pub fn reclaim(&mut self, completed_timeline: u64) -> usize {
        let mut freed = 0;
        while let Some(&(tag, slice)) = self.pending_retire.front() {
            if tag > completed_timeline {
                break;
            }
            self.pending_retire.pop_front();
            self.vram.free(slice);
            freed += 1;
        }
        freed
    }

    /// Frees a slice from [`allocate_slice`](Self::allocate_slice) that was never inserted (or was
    /// handed back by [`insert`](Self::insert)).
    ///
    /// # Panics
    /// `offset-allocator` asserts when `slice` is already free. Freeing a slice twice, or freeing a
    /// copy of a slice the cache still owns, is a caller bug (ADR-0012 rule 7).
    pub fn free_slice(&mut self, slice: OffsetAlloc) {
        self.vram.free(slice);
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Number of slices waiting in the retire queue.
    #[must_use]
    pub fn pending_retire_len(&self) -> usize {
        self.pending_retire.len()
    }

    /// Free space of the underlying allocator.
    #[must_use]
    pub fn storage_report(&self) -> StorageReport {
        self.vram.storage_report()
    }

    fn push_front(&mut self, h: TexHandle) {
        let old_head = self.lru_head;
        if let Some(e) = self.entries.get_mut(h) {
            e.lru_prev = None;
            e.lru_next = old_head;
        }
        match old_head.and_then(|oh| self.entries.get_mut(oh)) {
            Some(head) => head.lru_prev = Some(h),
            None => self.lru_tail = Some(h),
        }
        self.lru_head = Some(h);
    }

    fn unlink(&mut self, h: TexHandle) {
        let Some(&CachedTexture {
            lru_prev, lru_next, ..
        }) = self.entries.get(h)
        else {
            return;
        };
        match lru_prev.and_then(|p| self.entries.get_mut(p)) {
            Some(prev) => prev.lru_next = lru_next,
            None => self.lru_head = lru_next,
        }
        match lru_next.and_then(|n| self.entries.get_mut(n)) {
            Some(next) => next.lru_prev = lru_prev,
            None => self.lru_tail = lru_prev,
        }
        if let Some(e) = self.entries.get_mut(h) {
            e.lru_prev = None;
            e.lru_next = None;
        }
    }
}

// ---------------------------------------------------------------------------
// G-3: dense-first slab index
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotRef {
    pub slab: u32,
    pub slot: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlabError {
    ZeroSlot,
    SlotLargerThanSlab,
    /// Every one of `max_slabs` slabs is full; also returned by `new` when the bookkeeping for
    /// `max_slabs` would not fit in `usize`.
    Exhausted,
    OutOfRange,
    DoubleFree,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FreeOutcome {
    StillUsed,
    /// The slab has no live slot left; the owner may discard that slab's page(s).
    SlabNowEmpty,
}

/// Slot bookkeeping over slabs of exactly one host page each. It owns no memory: slot `s` of slab
/// `b` is byte range `[b * page + s * slot_bytes, + slot_bytes)` of memory the caller owns.
pub struct DenseSlabPool {
    slot_bytes: usize,
    slab_bytes: usize,
    slots_per_slab: u32,
    words_per_slab: usize,
    max_slabs: u32,
    /// Slabs handed out at least once; slabs `>= opened` have never been used.
    opened: u32,
    live: Vec<u32>,
    bitmap: Vec<u64>,
}

impl DenseSlabPool {
    /// `slab_bytes = page_size`, `slots_per_slab = page_size / slot_bytes`, with
    /// `slots_per_slab.div_ceil(64)` bitmap words per slab. Every vector is sized for `max_slabs`
    /// here; nothing allocates afterwards.
    ///
    /// # Errors
    /// `ZeroSlot` for `slot_bytes == 0`; `SlotLargerThanSlab` for `slot_bytes > page_size`;
    /// `OutOfRange` when `page_size / slot_bytes` exceeds `u32::MAX`; `Exhausted` when the
    /// bookkeeping size overflows `usize`.
    pub fn new(slot_bytes: usize, max_slabs: u32, page_size: usize) -> Result<Self, SlabError> {
        if slot_bytes == 0 {
            return Err(SlabError::ZeroSlot);
        }
        if slot_bytes > page_size {
            return Err(SlabError::SlotLargerThanSlab);
        }
        let slots_per_slab =
            u32::try_from(page_size / slot_bytes).map_err(|_| SlabError::OutOfRange)?;
        let words_per_slab = slots_per_slab.div_ceil(64) as usize;
        let words = words_per_slab
            .checked_mul(max_slabs as usize)
            .ok_or(SlabError::Exhausted)?;
        Ok(Self {
            slot_bytes,
            slab_bytes: page_size,
            slots_per_slab,
            words_per_slab,
            max_slabs,
            opened: 0,
            live: vec![0; max_slabs as usize],
            bitmap: vec![0; words],
        })
    }

    /// [`new`](Self::new) with `page_size::host_page_size()`.
    ///
    /// # Errors
    /// As for [`new`](Self::new).
    pub fn with_host_page_size(slot_bytes: usize, max_slabs: u32) -> Result<Self, SlabError> {
        Self::new(slot_bytes, max_slabs, page_size::host_page_size())
    }

    /// Takes a free slot from the partially used slab with the most live slots. Opens an empty
    /// slab (a previously emptied one first, then a never-used one) only when no partial slab has
    /// room. Selection scans the slabs opened so far, which `max_slabs` bounds.
    ///
    /// # Errors
    /// `Exhausted` when all `max_slabs` slabs are full.
    pub fn alloc(&mut self) -> Result<SlotRef, SlabError> {
        let mut best: Option<(usize, u32)> = None;
        let mut first_empty: Option<usize> = None;
        for (idx, &live) in self.live[..self.opened as usize].iter().enumerate() {
            if live == 0 {
                first_empty = first_empty.or(Some(idx));
            } else if live < self.slots_per_slab && best.is_none_or(|(_, b)| live > b) {
                best = Some((idx, live));
            }
        }
        let slab = match (best, first_empty) {
            (Some((idx, _)), _) | (None, Some(idx)) => idx,
            (None, None) if self.opened < self.max_slabs => {
                self.opened += 1;
                self.opened as usize - 1
            }
            (None, None) => return Err(SlabError::Exhausted),
        };
        let words = &mut self.bitmap[slab * self.words_per_slab..(slab + 1) * self.words_per_slab];
        for (w, word) in words.iter_mut().enumerate() {
            let slot = w * 64 + (!*word).trailing_zeros() as usize;
            if *word != u64::MAX && slot < self.slots_per_slab as usize {
                *word |= 1u64 << (slot % 64);
                self.live[slab] += 1;
                return Ok(SlotRef {
                    slab: u32::try_from(slab).map_err(|_| SlabError::OutOfRange)?,
                    slot: u32::try_from(slot).map_err(|_| SlabError::OutOfRange)?,
                });
            }
        }
        // `live < slots_per_slab` guarantees a clear bit within the first `slots_per_slab` bits.
        Err(SlabError::Exhausted)
    }

    /// Releases `r`.
    ///
    /// # Errors
    /// `OutOfRange` for a slab that was never opened or a slot index past the slab;
    /// `DoubleFree` when the slot is not live. State is unchanged on error.
    pub fn free(&mut self, r: SlotRef) -> Result<FreeOutcome, SlabError> {
        if r.slab >= self.opened || r.slot >= self.slots_per_slab {
            return Err(SlabError::OutOfRange);
        }
        let slab = r.slab as usize;
        let slot = r.slot as usize;
        let word = &mut self.bitmap[slab * self.words_per_slab + slot / 64];
        let bit = 1u64 << (slot % 64);
        if *word & bit == 0 {
            return Err(SlabError::DoubleFree);
        }
        *word &= !bit;
        self.live[slab] -= 1;
        Ok(if self.live[slab] == 0 {
            FreeOutcome::SlabNowEmpty
        } else {
            FreeOutcome::StillUsed
        })
    }

    #[must_use]
    pub const fn slots_per_slab(&self) -> u32 {
        self.slots_per_slab
    }

    /// Live slots in `slab`; 0 for a slab that is out of range.
    #[must_use]
    pub fn live_slots(&self, slab: u32) -> u32 {
        self.live.get(slab as usize).copied().unwrap_or(0)
    }

    /// Slabs holding at least one live slot.
    #[must_use]
    pub fn slabs_in_use(&self) -> usize {
        self.live.iter().filter(|&&l| l > 0).count()
    }

    #[must_use]
    pub const fn slab_bytes(&self) -> usize {
        self.slab_bytes
    }

    #[must_use]
    pub const fn slot_bytes(&self) -> usize {
        self.slot_bytes
    }
}

#[cfg(all(test, feature = "alloc_guard"))]
#[global_allocator]
static ALLOC_GUARD: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

#[cfg(test)]
mod tests;
