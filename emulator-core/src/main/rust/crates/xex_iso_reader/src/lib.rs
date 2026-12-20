#![forbid(unsafe_code)]
#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use std::sync::atomic::{AtomicU64, Ordering};

pub const STATUS_OK: i32 = 0;
pub const STATUS_INVALID_ARG: i32 = -1;
pub const STATUS_IO_ERROR: i32 = -5;

/// XEX2 magic header bytes (`"XEX2"`).
pub const XEX2_MAGIC: [u8; 4] = *b"XEX2";
/// Xbox 360 ISO/XGD volume descriptor magic at sector 32 (`0x10000` relative to partition base).
pub const XGD_MEDIA_MAGIC: &[u8; 20] = b"MICROSOFT*XBOX*MEDIA";
/// Default prefetch ring size: 8 MiB.
pub const DEFAULT_PREFETCH_BYTES: usize = 8 * 1024 * 1024;
/// Hard upper bound on prefetch ring allocation (64 MiB) to prevent FFI OOM/panic (`AS-5`).
pub const MAX_PREFETCH_BYTES: usize = 64 * 1024 * 1024;
/// Default prefetch chunk size: 256 KiB.
pub const DEFAULT_CHUNK_BYTES: usize = 256 * 1024;

/// Format codes matching `XeTitleMeta.format` in `contracts/ffi/media-and-io.md`.
pub const FORMAT_UNKNOWN: u8 = 0;
pub const FORMAT_ISO: u8 = 1;
pub const FORMAT_GOD: u8 = 2;
pub const FORMAT_XEX: u8 = 3;

/// Parsed Xbox 360 title metadata returned by `xe_reader_probe`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::pub_underscore_fields)]
pub struct XeTitleMeta {
    pub title_id: u32,
    pub format: u8,
    pub unreadable: u8,
    pub _pad: [u8; 2],
    pub size_bytes: u64,
    pub title_utf8: [u8; 128],
    pub error_utf8: [u8; 128],
}

impl Default for XeTitleMeta {
    fn default() -> Self {
        Self {
            title_id: 0,
            format: FORMAT_UNKNOWN,
            unreadable: 0,
            _pad: [0; 2],
            size_bytes: 0,
            title_utf8: [0; 128],
            error_utf8: [0; 128],
        }
    }
}

/// Safe positional block-reader trait (implemented over `saf_vfs` or test fixtures).
pub trait BlockReader: Send + Sync {
    /// Reads up to `dst.len()` bytes starting at `offset`.
    ///
    /// # Errors
    /// Returns negative `XeStatus` on I/O failure.
    fn read_at(&self, offset: u64, dst: &mut [u8]) -> Result<usize, i32>;

    /// Total known file size in bytes.
    fn size_bytes(&self) -> u64;
}

/// Returns `true` if `header` begins with the XEX2 magic signature.
#[must_use]
pub fn has_xex2_magic(header: &[u8]) -> bool {
    header.len() >= 4 && header[..4] == XEX2_MAGIC
}

fn write_fixed_utf8(dst: &mut [u8; 128], text: &str) {
    dst.fill(0);
    let bytes = text.as_bytes();
    let n = usize::min(bytes.len(), dst.len().saturating_sub(1));
    dst[..n].copy_from_slice(&bytes[..n]);
}

fn read_be_u32(buf: &[u8], off: usize) -> Option<u32> {
    let slice = buf.get(off..off + 4)?;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Probes an ISO/GOD/XEX image via `reader` without copying the full file.
#[must_use]
pub fn probe_title<R: BlockReader>(reader: &R) -> XeTitleMeta {
    let mut meta = XeTitleMeta {
        size_bytes: reader.size_bytes(),
        ..XeTitleMeta::default()
    };

    let mut head = [0u8; 1024];
    let Ok(n) = reader.read_at(0, &mut head) else {
        meta.unreadable = 1;
        write_fixed_utf8(&mut meta.error_utf8, "I/O error reading image header");
        return meta;
    };

    if n < 24 {
        meta.unreadable = 1;
        write_fixed_utf8(&mut meta.error_utf8, "Image truncated (< 24 bytes)");
        return meta;
    }

    // 1. Check XEX2 header
    if has_xex2_magic(&head[..n]) {
        meta.format = FORMAT_XEX;
        if let Some(tid) = parse_xex2_title_id(reader, &head[..n]) {
            meta.title_id = tid;
            write_fixed_utf8(&mut meta.title_utf8, &format!("XEX Title {tid:08X}"));
        } else {
            write_fixed_utf8(&mut meta.title_utf8, "Xbox 360 XEX2 Executable");
        }
        return meta;
    }

    // 2. Check GOD / STFS container ("LIVE", "PIRS", "CON ")
    if &head[..4] == b"LIVE" || &head[..4] == b"PIRS" || &head[..4] == b"CON " {
        meta.format = FORMAT_GOD;
        if n >= 0x364 {
            meta.title_id = read_be_u32(&head, 0x360).unwrap_or(0);
            write_fixed_utf8(
                &mut meta.title_utf8,
                &format!("GOD Title {:08X}", meta.title_id),
            );
        } else {
            meta.unreadable = 1;
            write_fixed_utf8(&mut meta.error_utf8, "Truncated GOD/STFS header");
        }
        return meta;
    }

    // 3. Check Xbox 360 ISO/XGD magic at known partition offsets + 0x10000
    let xgd_partitions: [u64; 5] = [
        0x0000_0000,
        0x0208_0000,
        0x0FD9_0000,
        0x1830_0000,
        0x2080_0000,
    ];
    let mut magic_buf = [0u8; 20];
    for base in xgd_partitions {
        let probe_off = base.saturating_add(0x1_0000);
        if probe_off.saturating_add(20) <= meta.size_bytes
            && reader.read_at(probe_off, &mut magic_buf).unwrap_or(0) == 20
            && &magic_buf == XGD_MEDIA_MAGIC
        {
            meta.format = FORMAT_ISO;
            write_fixed_utf8(&mut meta.title_utf8, "Xbox 360 Disc Image (ISO)");
            return meta;
        }
    }

    meta.unreadable = 1;
    write_fixed_utf8(
        &mut meta.error_utf8,
        "Unrecognized or corrupt Xbox 360 image",
    );
    meta
}

fn parse_xex2_title_id<R: BlockReader>(reader: &R, head: &[u8]) -> Option<u32> {
    // XEX2 header: offset 20 = optional_header_count (u32 BE), followed by (id: u32, val: u32) pairs.
    let count = read_be_u32(head, 20)? as usize;
    let capped = usize::min(count, 64);
    for i in 0..capped {
        let entry_off = 24 + i * 8;
        let id = read_be_u32(head, entry_off)?;
        let val = read_be_u32(head, entry_off + 4)?;
        if id == 0x0004_0006 {
            // Execution Info header: val is file offset; title_id is at offset + 12 (u32 BE).
            let mut exec_info = [0u8; 16];
            if reader.read_at(u64::from(val), &mut exec_info).ok()? >= 16 {
                return read_be_u32(&exec_info, 12);
            }
        }
    }
    None
}

struct PrefetchSlot {
    chunk_index: u64,
    valid_len: usize,
    data: Vec<u8>,
}

/// Safe read-ahead prefetch ring (default 8 MiB / 256 KiB chunks) with stall telemetry.
pub struct PrefetchReader<R: BlockReader> {
    inner: R,
    chunk_bytes: usize,
    slots: Vec<Option<PrefetchSlot>>,
    read_stalls: AtomicU64,
    cache_hits: AtomicU64,
}

impl<R: BlockReader> PrefetchReader<R> {
    /// Opens a prefetch ring sized to `prefetch_bytes` (default 8 MiB if 0).
    #[must_use]
    pub fn open(inner: R, prefetch_bytes: usize) -> Self {
        Self::open_with_chunk(inner, prefetch_bytes, DEFAULT_CHUNK_BYTES)
    }

    /// Opens a prefetch ring with explicit `chunk_bytes`.
    #[must_use]
    pub fn open_with_chunk(inner: R, prefetch_bytes: usize, chunk_bytes: usize) -> Self {
        let eff_chunk = chunk_bytes.max(1024);
        let eff_total = if prefetch_bytes == 0 {
            DEFAULT_PREFETCH_BYTES
        } else {
            prefetch_bytes.min(MAX_PREFETCH_BYTES)
        };
        let slot_count = (eff_total / eff_chunk).max(1).next_power_of_two();
        let mut slots = Vec::with_capacity(slot_count);
        for _ in 0..slot_count {
            slots.push(None);
        }
        Self {
            inner,
            chunk_bytes: eff_chunk,
            slots,
            read_stalls: AtomicU64::new(0),
            cache_hits: AtomicU64::new(0),
        }
    }

    #[must_use]
    pub fn read_stalls(&self) -> u64 {
        self.read_stalls.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn cache_hits(&self) -> u64 {
        self.cache_hits.load(Ordering::Relaxed)
    }

    /// Reads bytes at `offset` through the prefetch ring, falling back to `BlockReader::read_at` on miss.
    ///
    /// # Errors
    /// Returns negative `XeStatus` on underlying I/O error.
    pub fn read_at(&mut self, mut offset: u64, mut dst: &mut [u8]) -> Result<usize, i32> {
        let mut total_read = 0usize;
        let chunk_u64 = self.chunk_bytes as u64;
        let mask = self.slots.len() - 1;

        while !dst.is_empty() {
            let chunk_idx = offset / chunk_u64;
            #[allow(clippy::cast_possible_truncation)]
            let within = (offset % chunk_u64) as usize;
            #[allow(clippy::cast_possible_truncation)]
            let slot_idx = (chunk_idx as usize) & mask;

            let hit = self.slots[slot_idx]
                .as_ref()
                .is_some_and(|s| s.chunk_index == chunk_idx);

            if hit {
                self.cache_hits.fetch_add(1, Ordering::Relaxed);
            } else {
                self.read_stalls.fetch_add(1, Ordering::Relaxed);
                let mut buf = vec![0u8; self.chunk_bytes];
                let n = self.inner.read_at(chunk_idx * chunk_u64, &mut buf)?;
                self.slots[slot_idx] = Some(PrefetchSlot {
                    chunk_index: chunk_idx,
                    valid_len: n,
                    data: buf,
                });
            }

            let Some(slot) = self.slots[slot_idx].as_ref() else {
                break;
            };
            if within >= slot.valid_len {
                break;
            }
            let avail = slot.valid_len - within;
            let take = usize::min(avail, dst.len());
            dst[..take].copy_from_slice(&slot.data[within..within + take]);
            total_read += take;
            offset = offset.saturating_add(take as u64);
            dst = &mut dst[take..];
        }
        Ok(total_read)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MemReader(Vec<u8>);
    impl BlockReader for MemReader {
        fn read_at(&self, offset: u64, dst: &mut [u8]) -> Result<usize, i32> {
            let Ok(off) = usize::try_from(offset) else {
                return Ok(0);
            };
            if off >= self.0.len() {
                return Ok(0);
            }
            let n = usize::min(dst.len(), self.0.len() - off);
            dst[..n].copy_from_slice(&self.0[off..off + n]);
            Ok(n)
        }
        fn size_bytes(&self) -> u64 {
            self.0.len() as u64
        }
    }

    #[test]
    fn probes_synthetic_xex2_with_title_id() {
        let mut img = vec![0u8; 256];
        img[0..4].copy_from_slice(b"XEX2");
        img[20..24].copy_from_slice(&1u32.to_be_bytes()); // 1 optional header
        img[24..28].copy_from_slice(&0x0004_0006u32.to_be_bytes()); // Execution Info
        img[28..32].copy_from_slice(&128u32.to_be_bytes()); // offset 128
        img[140..144].copy_from_slice(&0x5443_07D5u32.to_be_bytes()); // Ninja Gaiden 2 synthetic ID

        let meta = probe_title(&MemReader(img));
        assert_eq!(meta.format, FORMAT_XEX);
        assert_eq!(meta.unreadable, 0);
        assert_eq!(meta.title_id, 0x5443_07D5);
    }

    #[test]
    fn probes_synthetic_iso_and_corrupt_image() {
        let mut iso = vec![0u8; 0x1_0040];
        iso[0x1_0000..0x1_0014].copy_from_slice(XGD_MEDIA_MAGIC);
        let meta = probe_title(&MemReader(iso));
        assert_eq!(meta.format, FORMAT_ISO);
        assert_eq!(meta.unreadable, 0);

        let corrupt = probe_title(&MemReader(b"short".to_vec()));
        assert_eq!(corrupt.unreadable, 1);
    }

    #[test]
    fn prefetch_ring_caches_chunks_and_tracks_stalls() {
        let data: Vec<u8> = (0..16_384u32).map(|i| (i & 0xFF) as u8).collect();
        let mut reader = PrefetchReader::open_with_chunk(MemReader(data.clone()), 8192, 2048);

        let mut out = [0u8; 512];
        assert_eq!(reader.read_at(0, &mut out).expect("read1"), 512);
        assert_eq!(reader.read_stalls(), 1);
        assert_eq!(reader.cache_hits(), 0);
        assert_eq!(&out[..], &data[0..512]);

        // Second read inside same 2048-byte chunk must hit cache with 0 new stalls.
        assert_eq!(reader.read_at(512, &mut out).expect("read2"), 512);
        assert_eq!(reader.read_stalls(), 1);
        assert_eq!(reader.cache_hits(), 1);
        assert_eq!(&out[..], &data[512..1024]);
    }

    #[test]
    fn prefetch_reader_clamps_huge_prefetch_bytes_without_panic() {
        let reader =
            PrefetchReader::open_with_chunk(MemReader(vec![0u8; 8192]), usize::MAX, 64 * 1024);
        assert!(reader.slots.len() <= (MAX_PREFETCH_BYTES / (64 * 1024)).next_power_of_two());
    }
}
