#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::collections::{HashMap, VecDeque};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::thread::{self, JoinHandle};

pub const STATUS_OK: i32 = 0;
pub const STATUS_INVALID_ARG: i32 = -1;
pub const STATUS_NOT_INITIALIZED: i32 = -2;
pub const STATUS_IO_ERROR: i32 = -5;
pub const STATUS_CACHE_CORRUPT: i32 = -12;
pub const STATUS_CACHE_STORAGE_LOW: i32 = -13;
pub const STATUS_RING_FULL: i32 = -14;

/// Hard maximum pipeline cache size: 4 GiB (`Gate 1 Decision #3`).
pub const HARD_MAX_CACHE_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Minimum free storage headroom preserved on volume: 2 GiB (`FR-PLC-4`).
pub const FREE_SPACE_FLOOR_BYTES: u64 = 2 * 1024 * 1024 * 1024;

const BLOB_MAGIC: [u8; 4] = *b"XPLC";
const BLOB_VERSION: u32 = 1;
/// Hard per-blob size cap (64 MiB) to prevent OOM `DoS` from corrupt/tampered cache headers (`AS-3`).
pub const MAX_BLOB_BYTES: usize = 64 * 1024 * 1024;
const INITIAL_DECOMPRESS_CAP: usize = 64 * 1024;

/// Cache partition identity binding driver SHA-256, Vulkan pipelineCacheUUID, vendor/device, and title.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::pub_underscore_fields)]
pub struct XeCacheIdentity {
    pub driver_sha256: [u8; 32],
    pub pipeline_cache_uuid: [u8; 16],
    pub vendor_id: u32,
    pub device_id: u32,
    pub title_id: u32,
    pub _pad: u32,
}

/// Snapshot of cache occupancy, hit/miss counters, and storage mode.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::pub_underscore_fields)]
pub struct XeCacheStats {
    pub current_bytes: u64,
    pub effective_cap_bytes: u64,
    pub hit_count: u64,
    pub miss_count: u64,
    pub eviction_count: u64,
    pub memory_only_mode: u8,
    pub _pad: [u8; 7],
}

/// Computes adaptive cap: `min(user_max_bytes, 4 GiB, max(0, free_bytes - 2 GiB))`.
#[must_use]
pub fn compute_adaptive_cap(user_max_bytes: u64, free_bytes: u64) -> u64 {
    let available = free_bytes.saturating_sub(FREE_SPACE_FLOOR_BYTES);
    user_max_bytes.min(HARD_MAX_CACHE_BYTES).min(available)
}

/// Pure-Rust 64-bit integrity hash (FNV-1a 64 mixed with avalanche finalizer, Miri-safe).
#[must_use]
pub fn checksum64(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in data {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^= h >> 33;
    h = h.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    h ^ (h >> 33)
}

/// Computes a deterministic 64-bit identity fingerprint for driver/device/title invalidation.
#[must_use]
pub fn identity_fingerprint(id: &XeCacheIdentity) -> u64 {
    let mut buf = [0u8; 60];
    buf[0..32].copy_from_slice(&id.driver_sha256);
    buf[32..48].copy_from_slice(&id.pipeline_cache_uuid);
    buf[48..52].copy_from_slice(&id.vendor_id.to_le_bytes());
    buf[52..56].copy_from_slice(&id.device_id.to_le_bytes());
    buf[56..60].copy_from_slice(&id.title_id.to_le_bytes());
    checksum64(&buf)
}

/// Pure-Rust lossless pack-bits RLE codec (Miri-safe, zero C FFI).
#[must_use]
pub fn compress_blob(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        let mut run = 1usize;
        while i + run < input.len() && run < 128 && input[i + run] == input[i] {
            run += 1;
        }
        if run >= 3 {
            #[allow(clippy::cast_possible_truncation)]
            out.push(0x80 | ((run - 1) as u8));
            out.push(input[i]);
            i += run;
        } else {
            let start = i;
            let mut lit = 0usize;
            while i + lit < input.len() && lit < 128 {
                if i + lit + 2 < input.len()
                    && input[i + lit] == input[i + lit + 1]
                    && input[i + lit] == input[i + lit + 2]
                {
                    break;
                }
                lit += 1;
            }
            #[allow(clippy::cast_possible_truncation)]
            out.push((lit - 1) as u8);
            out.extend_from_slice(&input[start..start + lit]);
            i += lit;
        }
    }
    out
}

/// Decompresses a blob created by `compress_blob`.
///
/// # Errors
/// Returns `STATUS_CACHE_CORRUPT` if the stream is truncated or exceeds `expected_len`.
pub fn decompress_blob(input: &[u8], expected_len: usize) -> Result<Vec<u8>, i32> {
    if expected_len > MAX_BLOB_BYTES {
        return Err(STATUS_CACHE_CORRUPT);
    }
    let mut out = Vec::with_capacity(expected_len.min(INITIAL_DECOMPRESS_CAP));
    let mut i = 0;
    while i < input.len() {
        let ctrl = input[i];
        i += 1;
        if (ctrl & 0x80) != 0 {
            let run = usize::from(ctrl & 0x7F) + 1;
            let Some(&val) = input.get(i) else {
                return Err(STATUS_CACHE_CORRUPT);
            };
            i += 1;
            if out.len().saturating_add(run) > expected_len {
                return Err(STATUS_CACHE_CORRUPT);
            }
            out.resize(out.len() + run, val);
        } else {
            let lit = usize::from(ctrl) + 1;
            let Some(slice) = input.get(i..i + lit) else {
                return Err(STATUS_CACHE_CORRUPT);
            };
            i += lit;
            if out.len().saturating_add(lit) > expected_len {
                return Err(STATUS_CACHE_CORRUPT);
            }
            out.extend_from_slice(slice);
        }
    }
    if out.len() != expected_len {
        return Err(STATUS_CACHE_CORRUPT);
    }
    Ok(out)
}

/// Computes FNV-1a 64-bit checksum over the 20-byte envelope header prefix and compressed payload (`AS-3`).
fn envelope_checksum64(header_prefix: &[u8], compressed: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in header_prefix.iter().chain(compressed.iter()) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Encodes a cache entry with magic, version, identity hash, uncompressed length, and
/// full-header-authenticated checksum (`AS-3`).
#[must_use]
pub fn encode_envelope(identity_hash: u64, payload: &[u8]) -> Vec<u8> {
    let compressed = compress_blob(payload);
    let mut header_prefix = [0u8; 20];
    header_prefix[0..4].copy_from_slice(&BLOB_MAGIC);
    header_prefix[4..8].copy_from_slice(&BLOB_VERSION.to_le_bytes());
    header_prefix[8..16].copy_from_slice(&identity_hash.to_le_bytes());
    #[allow(clippy::cast_possible_truncation)]
    header_prefix[16..20].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    let sum = envelope_checksum64(&header_prefix, &compressed);
    let mut buf = Vec::with_capacity(28 + compressed.len());
    buf.extend_from_slice(&header_prefix);
    buf.extend_from_slice(&sum.to_le_bytes());
    buf.extend_from_slice(&compressed);
    buf
}

/// Verifies integrity checksum (covering the 20-byte header + compressed payload), bounds `raw_len`
/// to `<= MAX_BLOB_BYTES`, checks identity hash, and decompresses a cache envelope (`AS-3`).
///
/// # Errors
/// Returns `STATUS_CACHE_CORRUPT` on header/checksum/identity mismatch, oversized length, or decompression failure.
pub fn decode_envelope(expected_identity_hash: u64, bytes: &[u8]) -> Result<Vec<u8>, i32> {
    if bytes.len() < 28
        || bytes.len() > MAX_BLOB_BYTES.saturating_add(1024 * 1024)
        || bytes[0..4] != BLOB_MAGIC
    {
        return Err(STATUS_CACHE_CORRUPT);
    }
    let ver = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if ver != BLOB_VERSION {
        return Err(STATUS_CACHE_CORRUPT);
    }
    let id_hash = u64::from_le_bytes(bytes[8..16].try_into().map_err(|_| STATUS_CACHE_CORRUPT)?);
    if id_hash != expected_identity_hash {
        return Err(STATUS_CACHE_CORRUPT);
    }
    let raw_len = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]) as usize;
    if raw_len > MAX_BLOB_BYTES {
        return Err(STATUS_CACHE_CORRUPT);
    }
    let stored_sum =
        u64::from_le_bytes(bytes[20..28].try_into().map_err(|_| STATUS_CACHE_CORRUPT)?);
    let compressed = &bytes[28..];
    if envelope_checksum64(&bytes[0..20], compressed) != stored_sum {
        return Err(STATUS_CACHE_CORRUPT);
    }
    decompress_blob(compressed, raw_len)
}

/// Bounded SPSC queue for non-blocking `put_async` handoff (verified under Miri).
/// Separate producer and consumer locks serialize concurrent same-role callers (e.g. concurrent
/// `put_async` or `flush_sync` alongside the background worker) while keeping producer and consumer
/// lock-free with respect to each other (`CR-M1`).
pub struct AsyncFlushQueue<T> {
    slots: Box<[UnsafeCell<Option<T>>]>,
    mask: usize,
    write_idx: AtomicUsize,
    read_idx: AtomicUsize,
    producer_lock: Mutex<()>,
    consumer_lock: Mutex<()>,
}

// SAFETY: SPSC protocol synchronizes producer vs consumer via Acquire/Release on write_idx and read_idx;
// producer_lock and consumer_lock serialize same-role callers.
unsafe impl<T: Send> Sync for AsyncFlushQueue<T> {}

impl<T> AsyncFlushQueue<T> {
    #[must_use]
    pub fn new(capacity: usize) -> Option<Self> {
        if capacity == 0 || !capacity.is_power_of_two() {
            return None;
        }
        let mut slots = Vec::with_capacity(capacity);
        for _ in 0..capacity {
            slots.push(UnsafeCell::new(None));
        }
        Some(Self {
            slots: slots.into_boxed_slice(),
            mask: capacity - 1,
            write_idx: AtomicUsize::new(0),
            read_idx: AtomicUsize::new(0),
            producer_lock: Mutex::new(()),
            consumer_lock: Mutex::new(()),
        })
    }

    /// Producer push (lock-free vs consumer; serialized across concurrent producers).
    /// Returns `Err(item)` if full.
    ///
    /// # Errors
    /// Returns `Err(item)` when the queue is full.
    pub fn push(&self, item: T) -> Result<(), T> {
        let Ok(_pguard) = self.producer_lock.lock() else {
            return Err(item);
        };
        let w = self.write_idx.load(Ordering::Relaxed);
        let r = self.read_idx.load(Ordering::Acquire);
        if w.wrapping_sub(r) >= self.slots.len() {
            return Err(item);
        }
        let idx = w & self.mask;
        // SAFETY: Producer exclusively owns slot at `w` prior to Release store.
        unsafe {
            *self.slots[idx].get() = Some(item);
        }
        self.write_idx.store(w.wrapping_add(1), Ordering::Release);
        Ok(())
    }

    /// Consumer pop (lock-free vs producer; serialized across concurrent consumers).
    pub fn pop(&self) -> Option<T> {
        let Ok(_cguard) = self.consumer_lock.lock() else {
            return None;
        };
        let r = self.read_idx.load(Ordering::Relaxed);
        let w = self.write_idx.load(Ordering::Acquire);
        if r == w {
            return None;
        }
        let idx = r & self.mask;
        // SAFETY: Consumer exclusively reads slot at `r` after Acquire load of write_idx.
        let item = unsafe { (*self.slots[idx].get()).take() };
        self.read_idx.store(r.wrapping_add(1), Ordering::Release);
        item
    }
}

/// Deterministic in-memory LRU index (Miri-safe) tracking byte budgets and evictions.
pub struct LruIndex {
    cap_bytes: u64,
    current_bytes: u64,
    evictions: u64,
    entries: HashMap<u64, Vec<u8>>,
    order: VecDeque<u64>,
}

impl LruIndex {
    #[must_use]
    pub fn new(cap_bytes: u64) -> Self {
        Self {
            cap_bytes,
            current_bytes: 0,
            evictions: 0,
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    #[must_use]
    pub const fn current_bytes(&self) -> u64 {
        self.current_bytes
    }

    #[must_use]
    pub const fn eviction_count(&self) -> u64 {
        self.evictions
    }

    pub fn insert(&mut self, key: u64, envelope: Vec<u8>) -> Vec<u64> {
        let mut evicted = Vec::new();
        let size = envelope.len() as u64;
        if let Some(old) = self.entries.remove(&key) {
            self.current_bytes = self.current_bytes.saturating_sub(old.len() as u64);
            self.order.retain(|&k| k != key);
        }
        if self.cap_bytes > 0 && size <= self.cap_bytes {
            while self.current_bytes.saturating_add(size) > self.cap_bytes {
                if let Some(victim) = self.order.pop_front() {
                    if let Some(v) = self.entries.remove(&victim) {
                        self.current_bytes = self.current_bytes.saturating_sub(v.len() as u64);
                        self.evictions += 1;
                        evicted.push(victim);
                    }
                } else {
                    break;
                }
            }
            self.current_bytes = self.current_bytes.saturating_add(size);
            self.entries.insert(key, envelope);
            self.order.push_back(key);
        }
        evicted
    }

    pub fn get(&mut self, key: u64) -> Option<&[u8]> {
        if self.entries.contains_key(&key) {
            self.order.retain(|&k| k != key);
            self.order.push_back(key);
            return self.entries.get(&key).map(Vec::as_slice);
        }
        None
    }

    pub fn remove(&mut self, key: u64) {
        if let Some(old) = self.entries.remove(&key) {
            self.current_bytes = self.current_bytes.saturating_sub(old.len() as u64);
            self.order.retain(|&k| k != key);
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.current_bytes = 0;
    }
}

struct FlushJob {
    key: u64,
    envelope: Vec<u8>,
}

/// Adaptive pipeline cache store with non-blocking async flush and atomic `.tmp` + `fsync` + `rename`.
pub struct PipelineCacheStore {
    dir: PathBuf,
    identity: XeCacheIdentity,
    identity_hash: u64,
    effective_cap_bytes: u64,
    memory_only_mode: bool,
    index: RwLock<LruIndex>,
    queue: Arc<AsyncFlushQueue<FlushJob>>,
    shutdown: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    hit_count: AtomicU64,
    miss_count: AtomicU64,
}

impl PipelineCacheStore {
    /// Opens a pipeline cache store with explicit volume `free_bytes` (enabling fault injection).
    ///
    /// # Errors
    /// Returns negative `XeStatus` on I/O failure creating the partition directory.
    #[allow(clippy::missing_panics_doc)]
    pub fn open_with_free_space(
        cache_dir: &Path,
        user_max_bytes: u64,
        free_bytes: u64,
        identity: XeCacheIdentity,
        spawn_flusher: bool,
    ) -> Result<Self, i32> {
        let effective_cap = compute_adaptive_cap(user_max_bytes, free_bytes);
        let memory_only = free_bytes < FREE_SPACE_FLOOR_BYTES || effective_cap == 0;
        let id_hash = identity_fingerprint(&identity);
        let part_dir = cache_dir.join(format!("{:08x}_{id_hash:016x}", identity.title_id));
        if !memory_only {
            fs::create_dir_all(&part_dir).map_err(|_| STATUS_IO_ERROR)?;
        }

        let mem_cap = if memory_only {
            64 * 1024 * 1024
        } else {
            effective_cap
        };
        let queue = Arc::new(AsyncFlushQueue::<FlushJob>::new(128).expect("pow2"));
        let shutdown = Arc::new(AtomicBool::new(false));

        let worker = if spawn_flusher && !memory_only {
            let q = Arc::clone(&queue);
            let sd = Arc::clone(&shutdown);
            let dir_clone = part_dir.clone();
            Some(thread::spawn(move || {
                while !sd.load(Ordering::Acquire) {
                    if let Some(job) = q.pop() {
                        let _ = write_atomic_blob(&dir_clone, job.key, &job.envelope);
                    } else {
                        thread::sleep(std::time::Duration::from_millis(5));
                    }
                }
                while let Some(job) = q.pop() {
                    let _ = write_atomic_blob(&dir_clone, job.key, &job.envelope);
                }
            }))
        } else {
            None
        };

        Ok(Self {
            dir: part_dir,
            identity,
            identity_hash: id_hash,
            effective_cap_bytes: effective_cap,
            memory_only_mode: memory_only,
            index: RwLock::new(LruIndex::new(mem_cap)),
            queue,
            shutdown,
            worker,
            hit_count: AtomicU64::new(0),
            miss_count: AtomicU64::new(0),
        })
    }

    /// Reads and verifies a cached blob into caller buffer.
    ///
    /// # Errors
    /// Returns `STATUS_CACHE_CORRUPT` if checksum/identity fails, or `STATUS_NOT_INITIALIZED` on miss.
    pub fn get(&self, key_xxh3: u64, out_buf: &mut [u8]) -> Result<usize, i32> {
        let maybe_env = {
            let Ok(mut guard) = self.index.write() else {
                return Err(STATUS_IO_ERROR);
            };
            guard.get(key_xxh3).map(<[u8]>::to_vec)
        };

        let env = if let Some(b) = maybe_env {
            b
        } else if !self.memory_only_mode {
            let path = blob_path(&self.dir, key_xxh3);
            let Ok(meta) = fs::metadata(&path) else {
                self.miss_count.fetch_add(1, Ordering::Relaxed);
                return Err(STATUS_NOT_INITIALIZED);
            };
            let max_file_len = (MAX_BLOB_BYTES as u64).saturating_add(1024 * 1024);
            if meta.len() > max_file_len {
                let _ = fs::remove_file(&path);
                self.miss_count.fetch_add(1, Ordering::Relaxed);
                return Err(STATUS_CACHE_CORRUPT);
            }
            if let Ok(disk_bytes) = fs::read(&path) {
                disk_bytes
            } else {
                self.miss_count.fetch_add(1, Ordering::Relaxed);
                return Err(STATUS_NOT_INITIALIZED);
            }
        } else {
            self.miss_count.fetch_add(1, Ordering::Relaxed);
            return Err(STATUS_NOT_INITIALIZED);
        };

        let Ok(raw) = decode_envelope(self.identity_hash, &env) else {
            if let Ok(mut guard) = self.index.write() {
                guard.remove(key_xxh3);
            }
            if !self.memory_only_mode {
                let _ = fs::remove_file(blob_path(&self.dir, key_xxh3));
            }
            self.miss_count.fetch_add(1, Ordering::Relaxed);
            return Err(STATUS_CACHE_CORRUPT);
        };

        if raw.len() > out_buf.len() {
            return Err(STATUS_INVALID_ARG);
        }
        out_buf[..raw.len()].copy_from_slice(&raw);
        self.hit_count.fetch_add(1, Ordering::Relaxed);
        Ok(raw.len())
    }

    /// Non-blocking enqueue of `data` to the in-memory index and background disk flusher.
    ///
    /// # Errors
    /// Returns `STATUS_RING_FULL` if the async flush queue is full.
    pub fn put_async(&self, key_xxh3: u64, data: &[u8]) -> Result<(), i32> {
        if data.len() > MAX_BLOB_BYTES {
            return Err(STATUS_INVALID_ARG);
        }
        let env = encode_envelope(self.identity_hash, data);
        let evicted = {
            let Ok(mut guard) = self.index.write() else {
                return Err(STATUS_IO_ERROR);
            };
            guard.insert(key_xxh3, env.clone())
        };
        if !self.memory_only_mode {
            for k in evicted {
                let _ = fs::remove_file(blob_path(&self.dir, k));
            }
            self.queue
                .push(FlushJob {
                    key: key_xxh3,
                    envelope: env,
                })
                .map_err(|_| STATUS_RING_FULL)?;
        }
        Ok(())
    }

    /// Synchronously drains pending flush jobs to disk (useful in tests and shutdown).
    pub fn flush_sync(&self) -> usize {
        let mut flushed = 0;
        while let Some(job) = self.queue.pop() {
            if !self.memory_only_mode
                && write_atomic_blob(&self.dir, job.key, &job.envelope).is_ok()
            {
                flushed += 1;
            }
        }
        flushed
    }

    #[must_use]
    pub fn stats(&self) -> XeCacheStats {
        let (current_bytes, eviction_count) = self
            .index
            .read()
            .map_or((0, 0), |g| (g.current_bytes(), g.eviction_count()));
        XeCacheStats {
            current_bytes,
            effective_cap_bytes: self.effective_cap_bytes,
            hit_count: self.hit_count.load(Ordering::Relaxed),
            miss_count: self.miss_count.load(Ordering::Relaxed),
            eviction_count,
            memory_only_mode: u8::from(self.memory_only_mode),
            _pad: [0; 7],
        }
    }

    pub fn clear(&self, title_id_or_zero: u32) -> i32 {
        if title_id_or_zero != 0 && title_id_or_zero != self.identity.title_id {
            return STATUS_OK;
        }
        if let Ok(mut guard) = self.index.write() {
            guard.clear();
        }
        if !self.memory_only_mode && self.dir.exists() {
            let _ = fs::remove_dir_all(&self.dir);
            let _ = fs::create_dir_all(&self.dir);
        }
        STATUS_OK
    }
}

impl Drop for PipelineCacheStore {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn blob_path(dir: &Path, key: u64) -> PathBuf {
    dir.join(format!("{key:016x}.xplc"))
}

fn write_atomic_blob(dir: &Path, key: u64, bytes: &[u8]) -> Result<(), i32> {
    let tmp = dir.join(format!("{key:016x}.xplc.tmp"));
    let dst = blob_path(dir, key);
    let mut f = File::create(&tmp).map_err(|_| STATUS_IO_ERROR)?;
    f.write_all(bytes).map_err(|_| STATUS_IO_ERROR)?;
    f.sync_all().map_err(|_| STATUS_IO_ERROR)?;
    fs::rename(&tmp, &dst).map_err(|_| STATUS_IO_ERROR)?;
    Ok(())
}

static STORE_TABLE: OnceLock<RwLock<HashMap<usize, PipelineCacheStore>>> = OnceLock::new();
static NEXT_STORE_HANDLE: AtomicUsize = AtomicUsize::new(1);

fn store_table() -> &'static RwLock<HashMap<usize, PipelineCacheStore>> {
    STORE_TABLE.get_or_init(|| RwLock::new(HashMap::new()))
}

/// FFI export: opens an adaptive pipeline cache store.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_pcs_open(
    cache_dir_utf8: *const u8,
    cache_dir_len: usize,
    user_max_bytes: u64,
    identity: *const XeCacheIdentity,
    out_handle: *mut usize,
) -> i32 {
    if cache_dir_utf8.is_null() || cache_dir_len == 0 || identity.is_null() || out_handle.is_null()
    {
        return STATUS_INVALID_ARG;
    }
    // SAFETY: Caller guarantees valid UTF-8 slice of length cache_dir_len.
    let dir_bytes = unsafe { core::slice::from_raw_parts(cache_dir_utf8, cache_dir_len) };
    let Ok(dir_str) = core::str::from_utf8(dir_bytes) else {
        return STATUS_INVALID_ARG;
    };
    // SAFETY: identity was checked non-null.
    let id = unsafe { *identity };
    // Default 8 GiB synthetic free space when opened via FFI without statvfs override.
    let free_bytes = 8 * 1024 * 1024 * 1024u64;
    let store = match PipelineCacheStore::open_with_free_space(
        Path::new(dir_str),
        user_max_bytes,
        free_bytes,
        id,
        true,
    ) {
        Ok(s) => s,
        Err(status) => return status,
    };
    let handle = NEXT_STORE_HANDLE.fetch_add(1, Ordering::Relaxed);
    let Ok(mut guard) = store_table().write() else {
        return STATUS_IO_ERROR;
    };
    guard.insert(handle, store);
    // SAFETY: out_handle was checked non-null.
    unsafe {
        *out_handle = handle;
    }
    STATUS_OK
}

/// FFI export: reads a verified decompressed cache blob.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_pcs_get(
    handle: usize,
    key_xxh3: u64,
    out_buf: *mut u8,
    buf_cap: usize,
    out_len: *mut usize,
) -> i32 {
    if out_len.is_null() || (buf_cap > 0 && out_buf.is_null()) {
        return STATUS_INVALID_ARG;
    }
    let Ok(guard) = store_table().read() else {
        return STATUS_IO_ERROR;
    };
    let Some(store) = guard.get(&handle) else {
        return STATUS_NOT_INITIALIZED;
    };
    let slice = if buf_cap == 0 {
        &mut []
    } else {
        // SAFETY: out_buf is non-null and caller guarantees buf_cap writable bytes.
        unsafe { core::slice::from_raw_parts_mut(out_buf, buf_cap) }
    };
    match store.get(key_xxh3, slice) {
        Ok(n) => {
            // SAFETY: out_len was checked non-null.
            unsafe {
                *out_len = n;
            }
            STATUS_OK
        }
        Err(status) => status,
    }
}

/// FFI export: non-blocking enqueue of a pipeline cache blob.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_pcs_put_async(
    handle: usize,
    key_xxh3: u64,
    data: *const u8,
    len: usize,
) -> i32 {
    if len > 0 && data.is_null() {
        return STATUS_INVALID_ARG;
    }
    let Ok(guard) = store_table().read() else {
        return STATUS_IO_ERROR;
    };
    let Some(store) = guard.get(&handle) else {
        return STATUS_NOT_INITIALIZED;
    };
    let slice = if len == 0 {
        &[]
    } else {
        // SAFETY: data is non-null and caller guarantees len readable bytes.
        unsafe { core::slice::from_raw_parts(data, len) }
    };
    match store.put_async(key_xxh3, slice) {
        Ok(()) => STATUS_OK,
        Err(status) => status,
    }
}

/// FFI export: returns cache statistics snapshot.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_pcs_get_stats(handle: usize, out_stats: *mut XeCacheStats) -> i32 {
    if out_stats.is_null() {
        return STATUS_INVALID_ARG;
    }
    let Ok(guard) = store_table().read() else {
        return STATUS_IO_ERROR;
    };
    let Some(store) = guard.get(&handle) else {
        return STATUS_NOT_INITIALIZED;
    };
    // SAFETY: out_stats was checked non-null.
    unsafe {
        *out_stats = store.stats();
    }
    STATUS_OK
}

/// FFI export: clears cached entries for `title_id_or_zero_for_all`.
#[no_mangle]
pub extern "C" fn xe_pcs_clear(handle: usize, title_id_or_zero_for_all: u32) -> i32 {
    let Ok(guard) = store_table().read() else {
        return STATUS_IO_ERROR;
    };
    let Some(store) = guard.get(&handle) else {
        return STATUS_NOT_INITIALIZED;
    };
    store.clear(title_id_or_zero_for_all)
}

/// FFI export: closes and flushes a pipeline cache store handle.
#[no_mangle]
pub extern "C" fn xe_pcs_close(handle: usize) -> i32 {
    let Ok(mut guard) = store_table().write() else {
        return STATUS_IO_ERROR;
    };
    if guard.remove(&handle).is_some() {
        STATUS_OK
    } else {
        STATUS_NOT_INITIALIZED
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptive_cap_respects_floor_and_4gib_ceiling() {
        let gib = 1024 * 1024 * 1024u64;
        assert_eq!(compute_adaptive_cap(8 * gib, 20 * gib), 4 * gib);
        assert_eq!(compute_adaptive_cap(4 * gib, 3 * gib), gib);
        assert_eq!(compute_adaptive_cap(4 * gib, 2 * gib), 0);
        assert_eq!(compute_adaptive_cap(4 * gib, gib), 0);
    }

    #[test]
    fn async_queue_and_lru_index_miri_safe() {
        let q = Arc::new(AsyncFlushQueue::<u64>::new(8).expect("pow2"));
        let prod = Arc::clone(&q);
        let t = thread::spawn(move || {
            for i in 0..32u64 {
                while prod.push(i).is_err() {
                    thread::yield_now();
                }
            }
        });
        let mut got = Vec::new();
        while got.len() < 32 {
            if let Some(v) = q.pop() {
                got.push(v);
            } else {
                thread::yield_now();
            }
        }
        t.join().expect("prod");
        assert_eq!(got, (0..32u64).collect::<Vec<_>>());

        let mut lru = LruIndex::new(100);
        assert!(lru.insert(1, vec![1u8; 60]).is_empty());
        let evicted = lru.insert(2, vec![2u8; 60]);
        assert_eq!(evicted, vec![1]);
        assert_eq!(lru.eviction_count(), 1);
        assert!(lru.get(2).is_some());
    }

    #[test]
    fn corrupt_envelope_and_driver_uuid_mismatch_rejected() {
        let id_a = XeCacheIdentity {
            driver_sha256: [0xAA; 32],
            pipeline_cache_uuid: [0x11; 16],
            vendor_id: 0x5143,
            device_id: 0x0830,
            title_id: 0x5443_07D5,
            _pad: 0,
        };
        let mut id_b = id_a;
        id_b.pipeline_cache_uuid[0] = 0x22;

        let hash_a = identity_fingerprint(&id_a);
        let hash_b = identity_fingerprint(&id_b);
        let payload = vec![0x42u8; 512];
        let mut env = encode_envelope(hash_a, &payload);
        assert_eq!(decode_envelope(hash_a, &env), Ok(payload));
        assert_eq!(decode_envelope(hash_b, &env), Err(STATUS_CACHE_CORRUPT));

        // Corrupt a payload byte -> checksum mismatch
        let last = env.len() - 1;
        env[last] ^= 0xFF;
        assert_eq!(decode_envelope(hash_a, &env), Err(STATUS_CACHE_CORRUPT));
    }

    #[test]
    fn low_storage_enters_memory_only_mode() {
        let gib = 1024 * 1024 * 1024u64;
        let id = XeCacheIdentity {
            title_id: 0x4D53_07F1,
            ..XeCacheIdentity::default()
        };
        let store = PipelineCacheStore::open_with_free_space(
            Path::new("/nonexistent/never_touched_in_mem_only"),
            4 * gib,
            gib, // < 2 GiB floor -> memory-only mode
            id,
            false,
        )
        .expect("memory-only open");
        assert_eq!(store.stats().memory_only_mode, 1);
        assert_eq!(store.stats().effective_cap_bytes, 0);
        store.put_async(7, b"shader_spirv_blob").expect("put");
        let mut out = [0u8; 64];
        let n = store.get(7, &mut out).expect("get");
        assert_eq!(&out[..n], b"shader_spirv_blob");
    }

    #[test]
    fn decode_envelope_rejects_tampered_raw_len_and_oversized_header() {
        let mut env = encode_envelope(0x1234, b"hello pipeline cache");
        env[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(decode_envelope(0x1234, &env), Err(STATUS_CACHE_CORRUPT));

        let mut env2 = encode_envelope(0x1234, b"hello pipeline cache");
        env2[16..20].copy_from_slice(&4096u32.to_le_bytes());
        assert_eq!(decode_envelope(0x1234, &env2), Err(STATUS_CACHE_CORRUPT));
    }

    #[test]
    fn async_flush_queue_concurrent_mpmc_is_race_free_under_miri() {
        let q = Arc::new(AsyncFlushQueue::<u64>::new(16).expect("queue"));
        let qp1 = Arc::clone(&q);
        let qp2 = Arc::clone(&q);
        let qc1 = Arc::clone(&q);
        let qc2 = Arc::clone(&q);

        let p1 = std::thread::spawn(move || {
            for i in 0..16u64 {
                let _ = qp1.push(i);
            }
        });
        let p2 = std::thread::spawn(move || {
            for i in 100..116u64 {
                let _ = qp2.push(i);
            }
        });
        let c1 = std::thread::spawn(move || {
            for _ in 0..24 {
                let _ = qc1.pop();
            }
        });
        let c2 = std::thread::spawn(move || {
            for _ in 0..24 {
                let _ = qc2.pop();
            }
        });
        p1.join().expect("p1");
        p2.join().expect("p2");
        c1.join().expect("c1");
        c2.join().expect("c2");
    }
}
