use super::*;

struct XorShift(u64);

impl XorShift {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % (n as u64)).unwrap_or(0)
    }
}

const fn iters(native: usize) -> usize {
    if cfg!(miri) {
        native / 20
    } else {
        native
    }
}

/// Walks the LRU list both ways and checks it against the slot map.
fn assert_lru_consistent(c: &ZeroAllocTextureCache) {
    let mut count = 0;
    let mut prev: Option<TexHandle> = None;
    let mut cur = c.lru_head;
    while let Some(h) = cur {
        let e = c.entries.get(h).expect("listed handle is live");
        assert_eq!(e.lru_prev, prev, "back link");
        prev = Some(h);
        cur = e.lru_next;
        count += 1;
        assert!(count <= c.entries.len(), "cycle in LRU list");
    }
    assert_eq!(c.lru_tail, prev, "tail");
    assert_eq!(count, c.entries.len(), "every entry is listed");
}

fn free_units(c: &ZeroAllocTextureCache) -> u32 {
    c.storage_report().total_free_space
}

#[test]
fn timeline_gates_lru_eviction() {
    let mut cache = ZeroAllocTextureCache::new(512, 8);
    let s1 = cache.allocate_slice(256, 1).expect("s1");
    let h1 = cache.insert(0x8000_0100, s1, 5).ok().expect("h1");
    let s2 = cache.allocate_slice(256, 1).expect("s2");
    let h2 = cache.insert(0x8000_0200, s2, 10).ok().expect("h2");
    // Tail h1 was last used at 5: nothing completed past 4 may be evicted.
    assert!(cache.allocate_slice(256, 4).is_none());
    assert!(cache.get(h1).is_some());
    let s3 = cache.allocate_slice(256, 5).expect("evicts h1");
    assert!(cache.get(h1).is_none());
    assert_eq!(cache.get(h2).map(|e| e.guest_addr), Some(0x8000_0200));
    cache.free_slice(s3);
    assert_lru_consistent(&cache);
}

#[test]
fn touch_moves_to_head_and_protects_from_eviction() {
    let mut cache = ZeroAllocTextureCache::new(288, 4);
    let a = cache.allocate_slice(96, 0).expect("a");
    let ha = cache.insert(1, a, 1).ok().expect("ha");
    let b = cache.allocate_slice(96, 0).expect("b");
    let hb = cache.insert(2, b, 1).ok().expect("hb");
    let c = cache.allocate_slice(96, 0).expect("c");
    let hc = cache.insert(3, c, 1).ok().expect("hc");
    assert!(cache.touch(ha, 2));
    assert_eq!(cache.lru_head, Some(ha));
    assert_eq!(cache.lru_tail, Some(hb));
    // A lower timeline does not lower the recorded last use.
    assert!(cache.touch(ha, 0));
    assert_eq!(cache.get(ha).map(|e| e.last_used_timeline), Some(2));
    let d = cache.allocate_slice(96, 1).expect("evicts hb, the tail");
    assert!(cache.get(hb).is_none());
    assert!(cache.get(ha).is_some() && cache.get(hc).is_some());
    cache.free_slice(d);
    assert_lru_consistent(&cache);
}

#[test]
fn allocate_slice_returns_none_instead_of_panicking() {
    let mut cache = ZeroAllocTextureCache::new(256, 4);
    assert!(cache.allocate_slice(0, 0).is_none());
    assert!(cache.allocate_slice(257, u64::MAX).is_none());
    assert!(cache.allocate_slice(u32::MAX, u64::MAX).is_none());
    let s = cache.allocate_slice(256, 0).expect("whole pool");
    let h = cache.insert(7, s, 100).ok().expect("h");
    // Tail still in flight.
    assert!(cache.allocate_slice(1, 99).is_none());
    assert!(cache.get(h).is_some());
    // Oversized requests must not evict anything.
    assert!(cache.allocate_slice(1000, u64::MAX).is_none());
    assert!(cache.get(h).is_some());
    let mut empty = ZeroAllocTextureCache::new(0, 0);
    assert!(empty.allocate_slice(1, 0).is_none());
}

#[test]
fn full_cache_hands_the_slice_back() {
    let mut cache = ZeroAllocTextureCache::new(1000, 2);
    for i in 0..2 {
        let s = cache.allocate_slice(10, 0).expect("slice");
        assert!(cache.insert(i, s, 0).is_ok());
    }
    let extra = cache.allocate_slice(10, 0).expect("space remains");
    let Err((err, back)) = cache.insert(9, extra, 0) else {
        panic!("third insert must fail");
    };
    assert_eq!(err, CacheError::Full);
    assert_eq!(back.offset, extra.offset);
    cache.free_slice(back);
    assert_eq!(free_units(&cache), 1000 - 20);
}

#[test]
fn stale_handles_are_rejected() {
    let mut cache = ZeroAllocTextureCache::new(64, 2);
    let s = cache.allocate_slice(32, 0).expect("s");
    let old = cache.insert(1, s, 0).ok().expect("old");
    assert_eq!(cache.retire(old, 0), Ok(()));
    assert!(cache.get(old).is_none());
    assert!(!cache.touch(old, 1));
    assert_eq!(cache.retire(old, 1), Err(CacheError::UnknownHandle));
    // The slot is reused; the old handle still must not resolve.
    let s = cache.allocate_slice(32, 0).expect("s");
    let new = cache.insert(2, s, 0).ok().expect("new");
    assert_ne!(old, new);
    assert!(cache.get(old).is_none());
    assert_eq!(cache.get(new).map(|e| e.guest_addr), Some(2));
    assert_eq!(
        cache.retire(TexHandle::default(), 0),
        Err(CacheError::UnknownHandle)
    );
}

#[test]
fn retire_feeds_the_queue_and_frees_only_after_the_timeline() {
    let mut cache = ZeroAllocTextureCache::new(128, 4);
    let s = cache.allocate_slice(128, 0).expect("whole pool");
    let h = cache.insert(1, s, 3).ok().expect("h");
    assert_eq!(cache.retire(h, 8), Ok(()));
    assert!(cache.is_empty());
    assert_eq!(cache.pending_retire_len(), 1);
    assert_eq!(free_units(&cache), 0);
    assert!(cache.allocate_slice(1, 7).is_none(), "GPU has not passed 8");
    assert_eq!(cache.pending_retire_len(), 1);
    assert_eq!(cache.reclaim(7), 0);
    let s = cache
        .allocate_slice(128, 8)
        .expect("retired slice was freed");
    assert_eq!(cache.pending_retire_len(), 0);
    cache.free_slice(s);
    assert_eq!(free_units(&cache), 128);
}

#[test]
fn retire_tags_never_precede_last_use_or_older_tags() {
    let mut cache = ZeroAllocTextureCache::new(100, 4);
    let a = cache.allocate_slice(10, 0).expect("a");
    let ha = cache.insert(1, a, 20).ok().expect("ha");
    let b = cache.allocate_slice(10, 0).expect("b");
    let hb = cache.insert(2, b, 1).ok().expect("hb");
    // Caller passes a timeline older than the entry's last use: the tag becomes 20.
    assert_eq!(cache.retire(ha, 5), Ok(()));
    // An older retirement queued behind a newer one inherits the newer tag.
    assert_eq!(cache.retire(hb, 2), Ok(()));
    assert_eq!(cache.reclaim(19), 0);
    assert_eq!(cache.reclaim(20), 2);
    assert_eq!(free_units(&cache), 100);
}

#[test]
fn retire_queue_full_leaves_entry_in_place() {
    let mut cache = ZeroAllocTextureCache::new(1000, 1);
    // Retire capacity is 2 * max_entries = 2.
    for i in 0..2 {
        let s = cache.allocate_slice(10, 0).expect("s");
        let h = cache.insert(i, s, 50).ok().expect("h");
        assert_eq!(cache.retire(h, 50), Ok(()));
    }
    let s = cache.allocate_slice(10, 0).expect("s");
    let h = cache.insert(9, s, 50).ok().expect("h");
    assert_eq!(cache.retire(h, 50), Err(CacheError::RetireQueueFull));
    assert_eq!(cache.get(h).map(|e| e.guest_addr), Some(9));
    assert_lru_consistent(&cache);
    assert_eq!(cache.reclaim(50), 2);
    assert_eq!(cache.retire(h, 50), Ok(()));
}

#[test]
fn random_operations_keep_lru_consistent_free_each_slice_once_and_never_grow() {
    // 3840 = 0b1111 << 8 is exactly representable in offset-allocator's bins.
    const VRAM: u32 = 3840;
    const MAX: u32 = 16;
    let mut rng = XorShift(0x2545_F491_4F6C_DD1D);
    let mut cache = ZeroAllocTextureCache::new(VRAM, MAX);
    let slot_cap = cache.entries.capacity();
    let retire_cap = cache.pending_retire.capacity();
    let mut handles: Vec<TexHandle> = Vec::new();
    let mut retired: Vec<TexHandle> = Vec::new();
    let mut now = 0u64;
    for _ in 0..iters(20_000) {
        now += 1;
        let completed = now.saturating_sub(3);
        match rng.below(5) {
            0 | 1 => {
                let units = u32::try_from(1 + rng.below(600)).unwrap_or(1);
                if let Some(s) = cache.allocate_slice(units, completed) {
                    match cache.insert(u32::try_from(now).unwrap_or(0), s, now) {
                        Ok(h) => handles.push(h),
                        Err((CacheError::Full, s)) => cache.free_slice(s),
                        Err(_) => unreachable!("insert only reports Full"),
                    }
                }
            }
            2 if !handles.is_empty() => {
                let h = handles[rng.below(handles.len())];
                let live = cache.get(h).is_some();
                assert_eq!(cache.touch(h, now), live);
            }
            3 if !handles.is_empty() => {
                let i = rng.below(handles.len());
                let h = handles[i];
                match cache.retire(h, now) {
                    Ok(()) => retired.push(handles.swap_remove(i)),
                    Err(CacheError::UnknownHandle) => {
                        assert!(cache.get(h).is_none());
                        handles.swap_remove(i);
                    }
                    Err(CacheError::RetireQueueFull) => assert!(cache.get(h).is_some()),
                    Err(CacheError::Full) => unreachable!(),
                }
            }
            _ => {
                cache.reclaim(completed);
            }
        }
        assert_lru_consistent(&cache);
        assert!(cache.len() <= MAX as usize);
        assert!(cache.pending_retire_len() <= 2 * MAX as usize);
        assert_eq!(cache.entries.capacity(), slot_cap, "slot map grew");
        assert_eq!(
            cache.pending_retire.capacity(),
            retire_cap,
            "retire queue grew"
        );
    }
    for h in &retired {
        assert!(cache.get(*h).is_none(), "retired handle resolved");
    }
    // Retire everything that is still live, then let the GPU pass every tag.
    for h in handles {
        while cache.get(h).is_some() && cache.retire(h, now) == Err(CacheError::RetireQueueFull) {
            cache.reclaim(u64::MAX);
        }
    }
    cache.reclaim(u64::MAX);
    assert!(cache.is_empty());
    assert_eq!(cache.pending_retire_len(), 0);
    assert_eq!(free_units(&cache), VRAM, "every slice freed exactly once");
    let whole = cache.allocate_slice(VRAM, 0).expect("free space coalesced");
    assert_eq!(whole.offset, 0);
}

#[test]
fn new_clamps_entry_count() {
    let c = ZeroAllocTextureCache::new(10, 0);
    assert_eq!(c.max_entries, 1);
    assert!(c.entries.capacity() >= 1);
    assert!(c.pending_retire.capacity() >= 2);
}

// --- DenseSlabPool ------------------------------------------------------------------------------

const PAGE_16K: usize = 1 << 14;

#[test]
fn slab_rejects_invalid_slot_sizes() {
    assert_eq!(
        DenseSlabPool::new(0, 4, PAGE_16K).err(),
        Some(SlabError::ZeroSlot)
    );
    assert_eq!(
        DenseSlabPool::new(PAGE_16K + 1, 4, PAGE_16K).err(),
        Some(SlabError::SlotLargerThanSlab)
    );
    assert_eq!(
        DenseSlabPool::new(8, 4, 0).err(),
        Some(SlabError::SlotLargerThanSlab)
    );
    let one = DenseSlabPool::new(PAGE_16K, 4, PAGE_16K).expect("slot == slab");
    assert_eq!(one.slots_per_slab(), 1);
}

#[test]
fn slab_has_no_64_slot_cap_and_is_page_sized() {
    let mut pool = DenseSlabPool::new(16, 2, PAGE_16K).expect("pool");
    assert_eq!(pool.slots_per_slab(), 1024);
    assert_eq!(pool.slab_bytes(), PAGE_16K);
    for i in 0..1024 {
        assert_eq!(pool.alloc(), Ok(SlotRef { slab: 0, slot: i }));
    }
    assert_eq!(pool.alloc(), Ok(SlotRef { slab: 1, slot: 0 }));
    let host = DenseSlabPool::with_host_page_size(48, 1).expect("host pool");
    assert_eq!(host.slab_bytes(), page_size::host_page_size());
    assert_eq!(host.slab_bytes() % page_size::host_page_size(), 0);
}

#[test]
fn slab_free_reports_errors_and_empty_slabs() {
    let mut pool = DenseSlabPool::new(1024, 2, PAGE_16K).expect("pool");
    let a = pool.alloc().expect("a");
    let b = pool.alloc().expect("b");
    assert_eq!(
        pool.free(SlotRef { slab: 1, slot: 0 }),
        Err(SlabError::OutOfRange)
    );
    assert_eq!(
        pool.free(SlotRef { slab: 0, slot: 16 }),
        Err(SlabError::OutOfRange)
    );
    assert_eq!(pool.free(a), Ok(FreeOutcome::StillUsed));
    assert_eq!(pool.free(a), Err(SlabError::DoubleFree));
    assert_eq!(pool.live_slots(0), 1);
    assert_eq!(pool.free(b), Ok(FreeOutcome::SlabNowEmpty));
    assert_eq!(pool.live_slots(0), 0);
    assert_eq!(pool.live_slots(99), 0);
}

#[test]
fn slab_exhaustion_is_an_error_not_growth() {
    let mut pool = DenseSlabPool::new(PAGE_16K / 2, 2, PAGE_16K).expect("pool");
    let live_cap = pool.live.capacity();
    let bitmap_cap = pool.bitmap.capacity();
    for _ in 0..4 {
        pool.alloc().expect("slot");
    }
    assert_eq!(pool.alloc(), Err(SlabError::Exhausted));
    assert_eq!(pool.live.capacity(), live_cap);
    assert_eq!(pool.bitmap.capacity(), bitmap_cap);
    let mut none = DenseSlabPool::new(64, 0, PAGE_16K).expect("zero slabs");
    assert_eq!(none.alloc(), Err(SlabError::Exhausted));
}

#[test]
fn slab_prefers_most_full_partial_then_emptied_then_fresh() {
    let mut pool = DenseSlabPool::new(PAGE_16K / 4, 4, PAGE_16K).expect("pool");
    let refs: Vec<SlotRef> = (0..12).map(|_| pool.alloc().expect("slot")).collect();
    // Slabs 0, 1, 2 are full. Leave slab 0 with 3 live, slab 1 with 2, slab 2 with 0.
    pool.free(refs[0]).expect("free");
    for r in &refs[4..6] {
        pool.free(*r).expect("free");
    }
    for r in &refs[8..12] {
        pool.free(*r).expect("free");
    }
    assert_eq!(pool.alloc().map(|r| r.slab), Ok(0), "fullest partial first");
    assert_eq!(pool.alloc().map(|r| r.slab), Ok(1));
    assert_eq!(pool.alloc().map(|r| r.slab), Ok(1));
    assert_eq!(
        pool.alloc().map(|r| r.slab),
        Ok(2),
        "emptied slab before a fresh one"
    );
    assert_eq!(pool.opened, 3);
}

/// The paper's model with lifetimes interleaved: 1,000 128-byte objects allocated into 16 KiB
/// slabs, 90% of them (picked pseudo-randomly) freed shortly after allocation, 100 kept.
/// Dense-first keeps refilling the holes of the fullest slab, so the survivors end up in at most
/// `ceil(100 / 128) + 1` slabs.
#[test]
fn dense_first_packs_survivors_of_scattered_frees() {
    let mut pool = DenseSlabPool::new(128, 16, PAGE_16K).expect("pool");
    assert_eq!(pool.slots_per_slab(), 128);
    let mut rng = XorShift(0x9E37_79B9_7F4A_7C15);
    let mut keep = [false; 1000];
    let mut kept = 0;
    while kept < 100 {
        let i = rng.below(1000);
        if !keep[i] {
            keep[i] = true;
            kept += 1;
        }
    }
    let mut transient: Vec<SlotRef> = Vec::new();
    for &k in &keep {
        let r = pool.alloc().expect("slot");
        if !k {
            transient.push(r);
        }
        // Each transient object dies a short, pseudo-random time after it was allocated.
        while transient.len() > 1 + rng.below(48) {
            let victim = transient.swap_remove(rng.below(transient.len()));
            pool.free(victim).expect("free");
        }
    }
    for r in transient {
        pool.free(r).expect("free");
    }
    let total: u32 = (0..16).map(|s| pool.live_slots(s)).sum();
    assert_eq!(total, 100);
    assert!(
        pool.slabs_in_use() <= 100usize.div_ceil(128) + 1,
        "{} slabs",
        pool.slabs_in_use()
    );
}

/// The paper's model taken literally: 1,000 objects live at once, then 90% freed at scattered
/// positions. Frees cannot move objects, so the slabs still in use depend only on which objects
/// survive; what dense-first controls is where the next allocations go: into the fullest partial
/// slabs, without opening a new slab while any opened slab has room.
#[test]
fn dense_first_refills_fullest_slabs_after_scattered_frees() {
    let mut pool = DenseSlabPool::new(128, 16, PAGE_16K).expect("pool");
    let refs: Vec<SlotRef> = (0..1000).map(|_| pool.alloc().expect("slot")).collect();
    assert_eq!(pool.opened, 8);
    let mut rng = XorShift(0xD1B5_4A32_D192_ED03);
    let mut live: Vec<SlotRef> = refs;
    while live.len() > 100 {
        let victim = live.swap_remove(rng.below(live.len()));
        pool.free(victim).expect("free");
    }
    for _ in 0..900 {
        let fullest = (0..8)
            .map(|s| pool.live_slots(s))
            .filter(|&l| l > 0 && l < 128)
            .max()
            .expect("a partial slab exists");
        let r = pool.alloc().expect("slot");
        assert_eq!(
            pool.live_slots(r.slab),
            fullest + 1,
            "took the fullest partial slab"
        );
    }
    assert_eq!(pool.opened, 8, "no new slab while opened slabs had room");
}

#[cfg(feature = "alloc_guard")]
#[test]
fn cache_and_slab_hot_paths_do_not_allocate() {
    let mut cache = ZeroAllocTextureCache::new(1 << 16, 64);
    let mut pool = DenseSlabPool::new(256, 8, PAGE_16K).expect("pool");
    assert_no_alloc::assert_no_alloc(|| {
        let mut held: Option<TexHandle> = None;
        for frame in 1..=2_000u64 {
            let completed = frame - 1;
            if let Some(s) =
                cache.allocate_slice(1 + u32::try_from(frame % 900).unwrap_or(0), completed)
            {
                match cache.insert(u32::try_from(frame).unwrap_or(0), s, frame) {
                    Ok(h) => {
                        if let Some(prev) = held.replace(h) {
                            cache.touch(prev, frame);
                            let _ = cache.retire(prev, frame);
                        }
                    }
                    Err((_, s)) => cache.free_slice(s),
                }
            }
            cache.reclaim(completed);
            if let Ok(r) = pool.alloc() {
                let _ = pool.free(r);
            }
        }
    });
}
