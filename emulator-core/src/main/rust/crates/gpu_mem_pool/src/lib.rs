#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use core::num::NonZeroU32;
use std::collections::VecDeque;

use page_size::{align_up, host_page_size, madvise_dontneed_threshold, reclaim_large_buffer};

// ---------------------------------------------------------------------------
// Compile-time BlockCount vs TexelCount Newtypes (Tier 1 BC3 Volume Safety)
// ---------------------------------------------------------------------------

/// Distinct newtype for block-compressed counts (e.g. `ceil(texels / 4)` for 4x4 S3TC/BC blocks),
/// preventing 4.0x 3D depth-slice stride bugs at compile time.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockCount(pub u32);

/// Distinct newtype for raw texel counts.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TexelCount(pub u32);

impl TexelCount {
    /// Converts texel extent along one 4x4-block axis into `BlockCount` via `ceil(texels / 4)`.
    #[must_use]
    pub const fn to_bc_blocks(self) -> BlockCount {
        BlockCount(self.0.div_ceil(4))
    }
}

/// Computes the exact 3D BC volume slice stride in bytes (`row_pitch * ceil(height / 4)`).
#[must_use]
pub const fn bc3d_slice_stride_bytes(row_pitch_bytes: u32, height_texels: TexelCount) -> u64 {
    (row_pitch_bytes as u64) * (height_texels.to_bc_blocks().0 as u64)
}

// ---------------------------------------------------------------------------
// Tier 1: O(1) OffsetAllocator (256 Float Bins: 5-bit exp + 3-bit mantissa)
// ---------------------------------------------------------------------------

const NUM_TOP_BINS: usize = 32;
const BINS_PER_LEAF: usize = 8;
const NUM_LEAF_BINS: usize = NUM_TOP_BINS * BINS_PER_LEAF; // 256
const MAX_LEAF_BIN_U32: u32 = 255;
const MANTISSA_BITS: u32 = 3;
const MANTISSA_VALUE: u32 = 1 << MANTISSA_BITS;
const MANTISSA_MASK: u32 = MANTISSA_VALUE - 1;
const NO_NODE: u32 = u32::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OffsetAlloc {
    pub offset: u32,
    pub metadata: u32,
}

#[derive(Debug, Clone, Copy)]
struct OffsetNode {
    data_offset: u32,
    data_size: u32,
    bin_list_prev: u32,
    bin_list_next: u32,
    neighbor_prev: u32,
    neighbor_next: u32,
    used: bool,
}

impl Default for OffsetNode {
    fn default() -> Self {
        Self {
            data_offset: 0,
            data_size: 0,
            bin_list_prev: NO_NODE,
            bin_list_next: NO_NODE,
            neighbor_prev: NO_NODE,
            neighbor_next: NO_NODE,
            used: false,
        }
    }
}

fn uint_to_float_round_up(size: u32) -> u32 {
    if size < MANTISSA_VALUE {
        return size;
    }
    let highest_bit = size.ilog2();
    let mantissa_start_bit = highest_bit - MANTISSA_BITS;
    let exp = mantissa_start_bit + 1;
    let mut mantissa = (size >> mantissa_start_bit) & MANTISSA_MASK;
    let low_bits_mask = (1u32 << mantissa_start_bit) - 1;
    if (size & low_bits_mask) != 0 {
        mantissa += 1;
    }
    (exp << MANTISSA_BITS) + mantissa
}

fn uint_to_float_round_down(size: u32) -> u32 {
    if size < MANTISSA_VALUE {
        return size;
    }
    let highest_bit = size.ilog2();
    let mantissa_start_bit = highest_bit - MANTISSA_BITS;
    let exp = mantissa_start_bit + 1;
    let mantissa = (size >> mantissa_start_bit) & MANTISSA_MASK;
    (exp << MANTISSA_BITS) | mantissa
}

fn find_lowest_set_bit_after(bit_mask: u32, start_bit_index: u32) -> Option<u32> {
    if start_bit_index >= 32 {
        return None;
    }
    let mask_before_start = (1u32 << start_bit_index) - 1;
    let masked = bit_mask & !mask_before_start;
    if masked == 0 {
        None
    } else {
        Some(masked.trailing_zeros())
    }
}

/// Strictly O(1) out-of-band offset allocator using 256 float bins (max 12.5%, avg 6.25% waste)
/// with O(1) neighbor coalescing for Vulkan staging belts, buffer sub-allocation, and Xenos eDRAM.
pub struct OffsetAllocator {
    size: u32,
    used_bins_top: u32,
    used_bins: [u8; NUM_TOP_BINS],
    bin_indices: [u32; NUM_LEAF_BINS],
    nodes: Vec<OffsetNode>,
    free_nodes: Vec<u32>,
    free_storage: u32,
}

impl OffsetAllocator {
    /// Creates an allocator managing `size` abstract units (bytes or 5,120-byte eDRAM tiles)
    /// with pre-reserved node storage up to `max_allocs`.
    #[must_use]
    pub fn new(size: u32, max_allocs: u32) -> Self {
        let cap = (max_allocs as usize).max(16);
        let mut alloc = Self {
            size,
            used_bins_top: 0,
            used_bins: [0; NUM_TOP_BINS],
            bin_indices: [NO_NODE; NUM_LEAF_BINS],
            nodes: Vec::with_capacity(cap),
            free_nodes: Vec::with_capacity(cap),
            free_storage: 0,
        };
        if size > 0 {
            alloc.insert_node_into_bin(size, 0);
        }
        alloc
    }

    #[must_use]
    pub const fn free_storage(&self) -> u32 {
        self.free_storage
    }

    /// Allocates `size` units in O(1) time without touching GPU memory.
    pub fn allocate(&mut self, size: u32) -> Option<OffsetAlloc> {
        if size == 0 || size > self.free_storage {
            return None;
        }
        let min_bin = uint_to_float_round_up(size).min(MAX_LEAF_BIN_U32);
        let min_top_bin = (min_bin >> MANTISSA_BITS) as usize;
        let min_leaf_bin = min_bin & MANTISSA_MASK;

        let mut top_bin_index = min_top_bin;
        let mut leaf_bin_index: Option<u32> = None;

        if (self.used_bins_top & (1u32 << top_bin_index)) != 0 {
            leaf_bin_index = find_lowest_set_bit_after(u32::from(self.used_bins[top_bin_index]), min_leaf_bin);
        }
        if leaf_bin_index.is_none() {
            let next_top = find_lowest_set_bit_after(
                self.used_bins_top,
                u32::try_from(top_bin_index + 1).ok()?,
            )?;
            top_bin_index = next_top as usize;
            let all_leaf = u32::from(self.used_bins[top_bin_index]);
            if all_leaf == 0 {
                return None;
            }
            leaf_bin_index = Some(all_leaf.trailing_zeros());
        }

        let bin_index = (top_bin_index << MANTISSA_BITS) | (leaf_bin_index? as usize);
        let node_index = self.bin_indices[bin_index];
        if node_index == NO_NODE {
            return None;
        }

        let total_size = self.nodes[node_index as usize].data_size;
        if total_size < size {
            return None;
        }
        let offset = self.nodes[node_index as usize].data_offset;
        self.remove_node_from_bin(node_index);

        let remainder = total_size - size;
        self.nodes[node_index as usize].data_size = size;
        self.nodes[node_index as usize].used = true;

        if remainder > 0 {
            let next_node = self.insert_node_into_bin(remainder, offset + size);
            let old_neighbor_next = self.nodes[node_index as usize].neighbor_next;
            self.nodes[node_index as usize].neighbor_next = next_node;
            self.nodes[next_node as usize].neighbor_prev = node_index;
            self.nodes[next_node as usize].neighbor_next = old_neighbor_next;
            if old_neighbor_next != NO_NODE {
                self.nodes[old_neighbor_next as usize].neighbor_prev = next_node;
            }
        }

        Some(OffsetAlloc {
            offset,
            metadata: node_index,
        })
    }

    /// Frees `alloc` in O(1) time with immediate left/right neighbor coalescing.
    pub fn free(&mut self, alloc: OffsetAlloc) {
        let node_index = alloc.metadata;
        let Some(node) = self.nodes.get(node_index as usize).copied() else {
            return;
        };
        if !node.used {
            return;
        }
        let mut offset = node.data_offset;
        let mut size = node.data_size;
        let mut prev = node.neighbor_prev;
        let mut next = node.neighbor_next;

        if prev != NO_NODE && !self.nodes[prev as usize].used {
            let prev_node = self.nodes[prev as usize];
            offset = prev_node.data_offset;
            size += prev_node.data_size;
            let prev_prev = prev_node.neighbor_prev;
            self.remove_node_from_bin(prev);
            self.recycle_node(prev);
            prev = prev_prev;
        }
        if next != NO_NODE && !self.nodes[next as usize].used {
            let next_node = self.nodes[next as usize];
            size += next_node.data_size;
            let next_next = next_node.neighbor_next;
            self.remove_node_from_bin(next);
            self.recycle_node(next);
            next = next_next;
        }

        self.recycle_node(node_index);
        let merged = self.insert_node_into_bin(size, offset);
        self.nodes[merged as usize].neighbor_prev = prev;
        self.nodes[merged as usize].neighbor_next = next;
        if prev != NO_NODE {
            self.nodes[prev as usize].neighbor_next = merged;
        }
        if next != NO_NODE {
            self.nodes[next as usize].neighbor_prev = merged;
        }
    }

    fn alloc_node_slot(&mut self) -> u32 {
        if let Some(idx) = self.free_nodes.pop() {
            self.nodes[idx as usize] = OffsetNode::default();
            idx
        } else {
            let idx = u32::try_from(self.nodes.len()).unwrap_or(NO_NODE - 1);
            self.nodes.push(OffsetNode::default());
            idx
        }
    }

    fn recycle_node(&mut self, idx: u32) {
        self.nodes[idx as usize] = OffsetNode::default();
        self.free_nodes.push(idx);
    }

    fn insert_node_into_bin(&mut self, size: u32, offset: u32) -> u32 {
        let bin_index = uint_to_float_round_down(size).min(MAX_LEAF_BIN_U32) as usize;
        let top_bin = bin_index >> MANTISSA_BITS;
        let leaf_bin = bin_index & (MANTISSA_MASK as usize);

        let head = self.bin_indices[bin_index];
        if head == NO_NODE {
            self.used_bins[top_bin] |= 1u8 << leaf_bin;
            self.used_bins_top |= 1u32 << top_bin;
        }

        let node_idx = self.alloc_node_slot();
        self.nodes[node_idx as usize].data_offset = offset;
        self.nodes[node_idx as usize].data_size = size;
        self.nodes[node_idx as usize].bin_list_next = head;
        self.nodes[node_idx as usize].used = false;
        if head != NO_NODE {
            self.nodes[head as usize].bin_list_prev = node_idx;
        }
        self.bin_indices[bin_index] = node_idx;
        self.free_storage = self.free_storage.saturating_add(size);
        node_idx
    }

    fn remove_node_from_bin(&mut self, node_idx: u32) {
        let node = self.nodes[node_idx as usize];
        self.free_storage = self.free_storage.saturating_sub(node.data_size);
        if node.bin_list_prev == NO_NODE {
            let bin_index =
                uint_to_float_round_down(node.data_size).min(MAX_LEAF_BIN_U32) as usize;
            let top_bin = bin_index >> MANTISSA_BITS;
            let leaf_bin = bin_index & (MANTISSA_MASK as usize);
            self.bin_indices[bin_index] = node.bin_list_next;
            if node.bin_list_next == NO_NODE {
                self.used_bins[top_bin] &= !(1u8 << leaf_bin);
                if self.used_bins[top_bin] == 0 {
                    self.used_bins_top &= !(1u32 << top_bin);
                }
            } else {
                self.nodes[node.bin_list_next as usize].bin_list_prev = NO_NODE;
            }
        } else {
            self.nodes[node.bin_list_prev as usize].bin_list_next = node.bin_list_next;
            if node.bin_list_next != NO_NODE {
                self.nodes[node.bin_list_next as usize].bin_list_prev = node.bin_list_prev;
            }
        }
        self.nodes[node_idx as usize].bin_list_prev = NO_NODE;
        self.nodes[node_idx as usize].bin_list_next = NO_NODE;
    }

    #[must_use]
    pub const fn total_size(&self) -> u32 {
        self.size
    }
}

// ---------------------------------------------------------------------------
// Tier 4: Generational SlotMap + Intrusive O(1) LRU Texture Cache
// ---------------------------------------------------------------------------

/// Generational handle with ABA/stale-handle protection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TexHandle {
    pub index: u32,
    pub generation: NonZeroU32,
}

#[derive(Debug, Clone, Copy)]
pub struct CachedTexture {
    pub guest_addr: u32,
    pub vram_slice: OffsetAlloc,
    pub last_used_timeline: u64,
    pub lru_prev: Option<TexHandle>,
    pub lru_next: Option<TexHandle>,
}

struct ArenaSlot {
    generation: NonZeroU32,
    entry: Option<CachedTexture>,
}

/// Zero-allocation-per-frame GPU texture cache manager integrating `OffsetAllocator`,
/// generational handles, intrusive O(1) LRU eviction, and Vulkan timeline-semaphore gating.
pub struct ZeroAllocTextureCache {
    slots: Vec<ArenaSlot>,
    free_slots: Vec<u32>,
    vram_bins: OffsetAllocator,
    lru_head: Option<TexHandle>,
    lru_tail: Option<TexHandle>,
    pending_retire: VecDeque<(u64, OffsetAlloc)>,
}

impl ZeroAllocTextureCache {
    /// Pre-allocates dense arena slots and `pending_retire` queue at startup so hot loops
    /// perform zero heap allocations.
    #[must_use]
    pub fn new(vram_bytes: u32, max_entries: usize) -> Self {
        let cap = max_entries.clamp(64, u32::MAX as usize);
        let mut slots = Vec::with_capacity(cap);
        let mut free_slots = Vec::with_capacity(cap);
        for i in 0..cap {
            slots.push(ArenaSlot {
                generation: NonZeroU32::MIN,
                entry: None,
            });
            free_slots.push(u32::try_from(cap - 1 - i).unwrap_or(0));
        }
        Self {
            slots,
            free_slots,
            vram_bins: OffsetAllocator::new(vram_bytes, u32::try_from(cap).unwrap_or(u32::MAX)),
            lru_head: None,
            lru_tail: None,
            pending_retire: VecDeque::with_capacity(cap),
        }
    }

    /// Reclaims completed GPU slices and evicts cold LRU entries without touching global malloc.
    pub fn allocate_slice(&mut self, bytes: u32, completed_timeline: u64) -> Option<OffsetAlloc> {
        while let Some(&(tl, _)) = self.pending_retire.front() {
            if tl <= completed_timeline {
                let (_, alloc) = self.pending_retire.pop_front()?;
                self.vram_bins.free(alloc);
            } else {
                break;
            }
        }
        loop {
            if let Some(slice) = self.vram_bins.allocate(bytes) {
                return Some(slice);
            }
            let victim = self.lru_tail?;
            let entry = self.get(victim)?;
            if entry.last_used_timeline > completed_timeline {
                return None; // Graceful skip/defer instead of VRAM corruption or panic
            }
            self.evict_tail();
        }
    }

    /// Inserts a texture into the pre-allocated arena and links it at the MRU head.
    pub fn insert(&mut self, guest_addr: u32, vram_slice: OffsetAlloc, timeline: u64) -> Option<TexHandle> {
        let idx = self.free_slots.pop()?;
        let slot = &mut self.slots[idx as usize];
        let handle = TexHandle {
            index: idx,
            generation: slot.generation,
        };
        slot.entry = Some(CachedTexture {
            guest_addr,
            vram_slice,
            last_used_timeline: timeline,
            lru_prev: None,
            lru_next: self.lru_head,
        });
        if let Some(old_head) = self.lru_head {
            if let Some(head_entry) = self.get_mut(old_head) {
                head_entry.lru_prev = Some(handle);
            }
        } else {
            self.lru_tail = Some(handle);
        }
        self.lru_head = Some(handle);
        Some(handle)
    }

    /// Marks `handle` as recently used in O(1) time.
    pub fn touch(&mut self, handle: TexHandle, timeline: u64) -> bool {
        let Some(entry) = self.get(handle) else {
            return false;
        };
        if self.lru_head == Some(handle) {
            if let Some(e) = self.get_mut(handle) {
                e.last_used_timeline = timeline;
            }
            return true;
        }
        let prev = entry.lru_prev;
        let next = entry.lru_next;
        if let Some(p) = prev {
            if let Some(pe) = self.get_mut(p) {
                pe.lru_next = next;
            }
        }
        if let Some(n) = next {
            if let Some(ne) = self.get_mut(n) {
                ne.lru_prev = prev;
            }
        } else {
            self.lru_tail = prev;
        }
        let old_head = self.lru_head;
        if let Some(oh) = old_head {
            if let Some(ohe) = self.get_mut(oh) {
                ohe.lru_prev = Some(handle);
            }
        }
        if let Some(e) = self.get_mut(handle) {
            e.lru_prev = None;
            e.lru_next = old_head;
            e.last_used_timeline = timeline;
        }
        self.lru_head = Some(handle);
        true
    }

    #[must_use]
    pub fn get(&self, handle: TexHandle) -> Option<&CachedTexture> {
        let slot = self.slots.get(handle.index as usize)?;
        if slot.generation != handle.generation {
            return None;
        }
        slot.entry.as_ref()
    }

    fn get_mut(&mut self, handle: TexHandle) -> Option<&mut CachedTexture> {
        let slot = self.slots.get_mut(handle.index as usize)?;
        if slot.generation != handle.generation {
            return None;
        }
        slot.entry.as_mut()
    }

    fn evict_tail(&mut self) {
        if let Some(tail) = self.lru_tail {
            if let Some(slot) = self.slots.get_mut(tail.index as usize) {
                if slot.generation == tail.generation {
                    if let Some(entry) = slot.entry.take() {
                        slot.generation = slot.generation.checked_add(1).unwrap_or(NonZeroU32::MIN);
                        self.free_slots.push(tail.index);
                        self.lru_tail = entry.lru_prev;
                        if let Some(prev) = self.lru_tail {
                            if let Some(pe) = self.get_mut(prev) {
                                pe.lru_next = None;
                            }
                        } else {
                            self.lru_head = None;
                        }
                        self.vram_bins.free(entry.vram_slice);
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Vulkan Heap Policy (Adreno 830 sysmem LAZILY_ALLOCATED_BIT Guard & UBWC/AFBC)
// ---------------------------------------------------------------------------

/// Vulkan memory property bit constants matching `<vulkan/vulkan_core.h>`.
pub const VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT: u32 = 0x0000_0001;
pub const VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT: u32 = 0x0000_0002;
pub const VK_MEMORY_PROPERTY_HOST_COHERENT_BIT: u32 = 0x0000_0004;
pub const VK_MEMORY_PROPERTY_HOST_CACHED_BIT: u32 = 0x0000_0008;
pub const VK_MEMORY_PROPERTY_LAZILY_ALLOCATED_BIT: u32 = 0x0000_0010;

/// Maximum single `VkDeviceMemory` slab allocation (512 MiB, staying safely under Adreno's 1 GB ceiling).
pub const MAX_ADRENO_SLAB_BYTES: u64 = 512 * 1024 * 1024;

/// Sanitizes requested Vulkan memory property flags against the active Adreno 830 `sysmem` mode.
/// Critically disables `VK_MEMORY_PROPERTY_LAZILY_ALLOCATED_BIT` when `sysmem` is active to avoid
/// CPU page-fault overhead behind lazily backed attachments that write out to LPDDR5X.
#[must_use]
pub fn sanitize_vulkan_memory_properties(requested_props: u32) -> u32 {
    if turnip_loader::is_tu_debug_sysmem_enabled() {
        requested_props & !VK_MEMORY_PROPERTY_LAZILY_ALLOCATED_BIT
    } else {
        requested_props
    }
}

// ---------------------------------------------------------------------------
// Xenos 10 MiB eDRAM Interval-Ownership Tracker (2,048 x 5,120-byte tiles)
// ---------------------------------------------------------------------------

pub const XENOS_EDRAM_TILE_BYTES: usize = 5_120;
pub const XENOS_EDRAM_TOTAL_TILES: usize = 2_048;

/// Tracks Xenos eDRAM tile ownership `[base_tile, base_tile + count) mod 2048` in a compact
/// 256-byte bitset to suppress spurious non-overlapping ownership transfers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EdramTileTracker {
    owned_bits: [u64; XENOS_EDRAM_TOTAL_TILES / 64],
}

impl EdramTileTracker {
    #[must_use]
    pub const fn new() -> Self {
        Self { owned_bits: [0; 32] }
    }

    /// Marks `[base_tile, base_tile + count) mod 2048` as owned and returns `true` if any tile
    /// overlapped with a previously owned range (requiring a barrier/resolve).
    pub fn claim_range(&mut self, base_tile: usize, count: usize) -> bool {
        let mut overlapped = false;
        for i in 0..count.min(XENOS_EDRAM_TOTAL_TILES) {
            let tile = (base_tile + i) & (XENOS_EDRAM_TOTAL_TILES - 1);
            let word = tile >> 6;
            let bit = 1u64 << (tile & 63);
            if (self.owned_bits[word] & bit) != 0 {
                overlapped = true;
            }
            self.owned_bits[word] |= bit;
        }
        overlapped
    }

    pub fn clear(&mut self) {
        self.owned_bits.fill(0);
    }
}

// ---------------------------------------------------------------------------
// Android 16 KB Dense-First Slab Allocator & Large-Buffer Reclaim
// ---------------------------------------------------------------------------

/// Tracks occupancy across fixed-size 16 KB-aligned slabs so small metadata objects allocate
/// from the most-full partially occupied slab (dense-first packing).
pub struct DenseSlabPool {
    slab_bytes: usize,
    slot_bytes: usize,
    slots_per_slab: usize,
    slabs: Vec<u64>, // 1-bit occupancy per slot (up to 64 slots per slab)
}

impl DenseSlabPool {
    /// Creates a dense-first slab pool aligned to `host_page_size()`.
    #[must_use]
    pub fn new(slot_bytes: usize) -> Option<Self> {
        if slot_bytes == 0 {
            return None;
        }
        let slab_bytes = align_up(host_page_size());
        let slots_per_slab = (slab_bytes / slot_bytes).clamp(1, 64);
        Some(Self {
            slab_bytes,
            slot_bytes,
            slots_per_slab,
            slabs: Vec::new(),
        })
    }

    #[must_use]
    pub const fn slab_bytes(&self) -> usize {
        self.slab_bytes
    }

    #[must_use]
    pub const fn slot_bytes(&self) -> usize {
        self.slot_bytes
    }

    /// Allocates `(slab_index, slot_index)` from the most-full partially occupied slab.
    pub fn alloc_dense_first(&mut self) -> (usize, usize) {
        let full_mask = if self.slots_per_slab == 64 {
            u64::MAX
        } else {
            (1u64 << self.slots_per_slab) - 1
        };
        let mut best: Option<(usize, u32)> = None;
        for (idx, &mask) in self.slabs.iter().enumerate() {
            if mask != full_mask {
                let occ = mask.count_ones();
                if best.is_none_or(|(_, best_occ)| occ > best_occ) {
                    best = Some((idx, occ));
                }
            }
        }
        let slab_idx = if let Some((idx, _)) = best {
            idx
        } else {
            self.slabs.push(0);
            self.slabs.len() - 1
        };
        let free_bit = (!self.slabs[slab_idx]).trailing_zeros() as usize;
        self.slabs[slab_idx] |= 1u64 << free_bit;
        (slab_idx, free_bit)
    }

    /// Frees a slot and returns `true` if the slab is now completely empty and eligible for
    /// `madvise(MADV_DONTNEED)` above `madvise_dontneed_threshold()`.
    pub fn free_slot(&mut self, slab_idx: usize, slot_idx: usize) -> bool {
        let Some(mask) = self.slabs.get_mut(slab_idx) else {
            return false;
        };
        if slot_idx < self.slots_per_slab {
            *mask &= !(1u64 << slot_idx);
        }
        *mask == 0 && self.slab_bytes >= madvise_dontneed_threshold()
    }
}

/// Immediately reclaims physical RAM when returning cached temporary buffers > 64 KB.
///
/// # Errors
/// Propagates `page_size::reclaim_large_buffer` error codes.
pub fn return_temp_buffer_to_cache(ptr: *mut u8, len: usize) -> Result<(), i32> {
    reclaim_large_buffer(ptr, len)
}

// ---------------------------------------------------------------------------
// FFI Paired Deallocator (Prevents Rust <-> C++ Scudo Cross-Allocator Frees)
// ---------------------------------------------------------------------------

/// Paired FFI deallocator for `u8` buffers allocated in Rust and handed to C++.
///
/// # Safety
/// `ptr` must have been allocated by Rust's global allocator with `len` == `cap` or null.
#[no_mangle]
pub unsafe extern "C" fn xe_rust_free_bytes(ptr: *mut u8, len: usize) {
    if ptr.is_null() || len == 0 {
        return;
    }
    // SAFETY: Caller guarantees `ptr` came from `Box<[u8]>` / `Vec<u8>::into_boxed_slice` of length `len`.
    unsafe {
        drop(Box::from_raw(core::ptr::slice_from_raw_parts_mut(ptr, len)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bc3d_stride_uses_ceil_blocks_not_texels() {
        // 64x64x32 BC3 volume, 256-byte row pitch -> 256 * ceil(64/4) = 4,096 bytes/slice
        assert_eq!(bc3d_slice_stride_bytes(256, TexelCount(64)), 4_096);
    }

    #[test]
    fn offset_allocator_alloc_free_and_coalesce() {
        let mut alloc = OffsetAllocator::new(1024, 32);
        let a = alloc.allocate(256).expect("alloc a");
        let b = alloc.allocate(256).expect("alloc b");
        assert_eq!(a.offset, 0);
        assert_eq!(b.offset, 256);
        alloc.free(a);
        alloc.free(b);
        assert_eq!(alloc.free_storage(), 1024);
        let full = alloc.allocate(1024).expect("coalesced full alloc");
        assert_eq!(full.offset, 0);
    }

    #[test]
    fn zero_alloc_texture_cache_timeline_gating_and_eviction() {
        let mut cache = ZeroAllocTextureCache::new(512, 8);
        let s1 = cache.allocate_slice(256, 1).expect("s1");
        let h1 = cache.insert(0x1000, s1, 5).expect("h1");
        let s2 = cache.allocate_slice(256, 1).expect("s2");
        let _h2 = cache.insert(0x2000, s2, 10).expect("h2");
        // Both slices used at timeline 5 and 10 -> timeline 4 cannot evict!
        assert!(cache.allocate_slice(256, 4).is_none());
        // At timeline 5, h1 (LRU tail) is retired and safely evicted.
        let s3 = cache.allocate_slice(256, 5).expect("evicted s1");
        assert!(cache.get(h1).is_none());
        let _ = s3;
    }

    #[test]
    fn sysmem_disables_lazily_allocated_bit() {
        let flags = VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT | VK_MEMORY_PROPERTY_LAZILY_ALLOCATED_BIT;
        turnip_loader::apply_tu_debug_env(true);
        assert_eq!(
            sanitize_vulkan_memory_properties(flags),
            VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT
        );
        turnip_loader::apply_tu_debug_env(false);
        assert_eq!(sanitize_vulkan_memory_properties(flags), flags);
    }

    #[test]
    fn edram_tracker_detects_wraparound_overlap() {
        let mut edram = EdramTileTracker::new();
        assert!(!edram.claim_range(1008, 1260)); // wraps past 2048 -> 220
        assert!(edram.claim_range(100, 32)); // overlaps wrapped region!
        assert!(!edram.claim_range(400, 64)); // disjoint
    }

    #[test]
    fn dense_slab_pool_prefers_most_full_slab() {
        let mut pool = DenseSlabPool::new(1024).expect("pool");
        let (s0, _) = pool.alloc_dense_first();
        let (s1, _) = pool.alloc_dense_first();
        assert_eq!(s0, 0);
        assert_eq!(s1, 0);
    }
}
