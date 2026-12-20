//! Safe pure-Rust ZIP extractor + full ELF64 `EM_AARCH64` validator for Turnip driver packages.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::inflate::inflate_raw;
use crate::{DriverError, MAX_ENTRY_COUNT, MAX_UNCOMPRESSED_BYTES};

const SIG_EOCD: u32 = 0x0605_4b50;
const SIG_CDFH: u32 = 0x0201_4b50;
const SIG_LFH: u32 = 0x0403_4b50;
const METHOD_STORED: u16 = 0;
const METHOD_DEFLATE: u16 = 8;
const FLAG_DATA_DESCRIPTOR: u16 = 1 << 3;

/// Unix file type mask for symlinks in ZIP external attributes.
const UNIX_IFMT_MASK: u16 = 0o170_000;
const UNIX_IFLNK: u16 = 0o120_000;

/// ELF64 constants for `AArch64` shared objects (`CR-m7` / `AS-2`).
const ELF_MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];
const ELFCLASS64: u8 = 2;
const ELFDATA2LSB: u8 = 1;
const EV_CURRENT: u8 = 1;
const ET_DYN: u16 = 3;
const EM_AARCH64: u16 = 183;
const ELF64_EHDR_SIZE: usize = 64;
const ELF64_PHDR_SIZE: usize = 56;
const PT_LOAD: u32 = 1;
const PT_GNU_STACK: u32 = 0x6474_e551;
const PF_X: u32 = 1;
/// Android 15/16 16 KiB page alignment requirement for `PT_LOAD` segments (`GATE-C4`).
const REQUIRED_LOAD_ALIGN: u64 = 0x4000;

static STAGING_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Pure-Rust IEEE 802.3 CRC-32 (polynomial `0xEDB8_8320`) for ZIP entry integrity (`CR-m7`).
#[must_use]
pub fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

/// Validates a ZIP member path against Zip-Slip traversal and control/injection chars (`FR-DRV-3`).
#[must_use]
pub fn is_safe_zip_member_path(path: &str) -> bool {
    if path.is_empty()
        || path.starts_with('/')
        || path.starts_with('\\')
        || path.contains('\0')
        || path.contains(':')
        || path.bytes().any(|b| b < 0x20 || b == b'"' || b == b'\\')
    {
        return false;
    }
    !path
        .split('/')
        .any(|seg| seg.is_empty() || seg == ".." || seg == ".")
}

/// Restricts `.so` entry filenames to safe ASCII characters (`CR-m4`).
#[must_use]
pub fn is_safe_so_basename(path: &str) -> bool {
    if !is_safe_zip_member_path(path) {
        return false;
    }
    let Some(file_name) = Path::new(path).file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    !file_name.is_empty()
        && !file_name.starts_with('.')
        && !file_name.contains("..")
        && Path::new(file_name)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("so"))
        && file_name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Validates that `bytes` is a well-formed 64-bit little-endian `AArch64` `ET_DYN` ELF
/// with complete 64-byte `Elf64_Ehdr`, valid `Elf64_Phdr` table, 16 KiB-aligned `PT_LOAD`
/// segments, and non-executable `PT_GNU_STACK` (`CR-m7` / `AS-2`).
#[must_use]
pub fn is_valid_aarch64_elf(bytes: &[u8]) -> bool {
    if bytes.len() < ELF64_EHDR_SIZE {
        return false;
    }
    if bytes[0..4] != ELF_MAGIC
        || bytes[4] != ELFCLASS64
        || bytes[5] != ELFDATA2LSB
        || bytes[6] != EV_CURRENT
    {
        return false;
    }
    let e_type = u16::from_le_bytes([bytes[16], bytes[17]]);
    let e_machine = u16::from_le_bytes([bytes[18], bytes[19]]);
    let e_version = u32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    let e_phoff = u64::from_le_bytes([
        bytes[32], bytes[33], bytes[34], bytes[35], bytes[36], bytes[37], bytes[38], bytes[39],
    ]);
    let e_ehsize = u16::from_le_bytes([bytes[52], bytes[53]]);
    let e_phentsize = u16::from_le_bytes([bytes[54], bytes[55]]);
    let e_phnum = u16::from_le_bytes([bytes[56], bytes[57]]);

    if e_type != ET_DYN
        || e_machine != EM_AARCH64
        || e_version != 1
        || usize::from(e_ehsize) != ELF64_EHDR_SIZE
        || usize::from(e_phentsize) != ELF64_PHDR_SIZE
        || e_phnum == 0
    {
        return false;
    }

    let Ok(phoff) = usize::try_from(e_phoff) else {
        return false;
    };
    let Some(phtab_bytes) = usize::from(e_phnum).checked_mul(ELF64_PHDR_SIZE) else {
        return false;
    };
    let Some(phtab_end) = phoff.checked_add(phtab_bytes) else {
        return false;
    };
    if phoff < ELF64_EHDR_SIZE || phtab_end > bytes.len() {
        return false;
    }

    let mut load_count = 0usize;
    for i in 0..usize::from(e_phnum) {
        let off = phoff + i * ELF64_PHDR_SIZE;
        let p_type =
            u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]);
        let p_flags = u32::from_le_bytes([
            bytes[off + 4],
            bytes[off + 5],
            bytes[off + 6],
            bytes[off + 7],
        ]);
        let p_offset = u64::from_le_bytes([
            bytes[off + 8],
            bytes[off + 9],
            bytes[off + 10],
            bytes[off + 11],
            bytes[off + 12],
            bytes[off + 13],
            bytes[off + 14],
            bytes[off + 15],
        ]);
        let p_filesz = u64::from_le_bytes([
            bytes[off + 32],
            bytes[off + 33],
            bytes[off + 34],
            bytes[off + 35],
            bytes[off + 36],
            bytes[off + 37],
            bytes[off + 38],
            bytes[off + 39],
        ]);
        let p_align = u64::from_le_bytes([
            bytes[off + 48],
            bytes[off + 49],
            bytes[off + 50],
            bytes[off + 51],
            bytes[off + 52],
            bytes[off + 53],
            bytes[off + 54],
            bytes[off + 55],
        ]);

        if p_type == PT_LOAD {
            load_count += 1;
            let Some(seg_end) = p_offset.checked_add(p_filesz) else {
                return false;
            };
            if seg_end > bytes.len() as u64 {
                return false;
            }
            if p_align < REQUIRED_LOAD_ALIGN || !p_align.is_multiple_of(REQUIRED_LOAD_ALIGN) {
                return false;
            }
        } else if p_type == PT_GNU_STACK && (p_flags & PF_X) != 0 {
            // Reject executable stack (W^X / NX violation).
            return false;
        }
    }

    load_count > 0
}

fn read_u16(b: &[u8], off: usize) -> Result<u16, DriverError> {
    let slice = b.get(off..off + 2).ok_or(DriverError::ZipUnsafe)?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(b: &[u8], off: usize) -> Result<u32, DriverError> {
    let slice = b.get(off..off + 4).ok_or(DriverError::ZipUnsafe)?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Extracted metadata from an `AdrenoTools` driver ZIP.
#[derive(Debug, Clone)]
pub struct ExtractedDriver {
    pub entry_library_name: String,
    pub entry_library_path: PathBuf,
    pub meta_name: Option<String>,
    pub meta_driver_version: Option<String>,
    pub total_uncompressed_bytes: u64,
}

/// Minimal JSON string-field extractor for `AdrenoTools` `meta.json`.
fn extract_json_string(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let pos = json.find(&needle)?;
    let rest = &json[pos + needle.len()..];
    let colon = rest.find(':')?;
    let after_colon = rest[colon + 1..].trim_start();
    let stripped = after_colon.strip_prefix('"')?;
    let mut out = String::new();
    let mut escaped = false;
    for ch in stripped.chars() {
        if escaped {
            out.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

fn create_dir_0700(path: &Path) -> Result<(), DriverError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        let mut builder = fs::DirBuilder::new();
        builder.mode(0o700);
        builder.create(path).map_err(|_| DriverError::IoError)
    }
    #[cfg(not(unix))]
    {
        fs::create_dir(path).map_err(|_| DriverError::IoError)
    }
}

fn write_file_nofollow(path: &Path, bytes: &[u8], is_so: bool) -> Result<(), DriverError> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
        // O_NOFOLLOW prevents symlink following; start as 0o600, then chmod .so to 0o500.
        #[cfg(any(target_os = "linux", target_os = "android"))]
        const O_NOFOLLOW: i32 = 0o400_000;
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        const O_NOFOLLOW: i32 = 0;
        opts.mode(0o600).custom_flags(O_NOFOLLOW);
        let mut f = opts.open(path).map_err(|_| DriverError::IoError)?;
        f.write_all(bytes).map_err(|_| DriverError::IoError)?;
        f.sync_all().map_err(|_| DriverError::IoError)?;
        if is_so {
            fs::set_permissions(path, fs::Permissions::from_mode(0o500))
                .map_err(|_| DriverError::IoError)?;
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = is_so;
        let mut f = opts.open(path).map_err(|_| DriverError::IoError)?;
        f.write_all(bytes).map_err(|_| DriverError::IoError)?;
        Ok(())
    }
}

/// Safely validates and atomically extracts a Turnip `AdrenoTools` ZIP into `dest_dir`.
///
/// Security guarantees (`AS-2`, `CR-m7`):
/// - Rejects duplicate member names, symlinks, path traversal, and oversized archives.
/// - Verifies IEEE 802.3 CRC-32 and full ELF64 (`EM_AARCH64`, 16 KiB `PT_LOAD`, NX stack)
///   **in memory** before writing any file to disk.
/// - Extracts into a fresh `0o700` staging directory using `O_NOFOLLOW`, sets `.so` mode to
///   `0o500`, and atomically renames into `dest_dir`.
///
/// # Errors
/// Returns `DriverError` if the archive violates security limits or lacks a valid `AArch64` ELF.
#[allow(clippy::too_many_lines)]
pub fn extract_driver_zip(
    zip_bytes: &[u8],
    dest_dir: &Path,
) -> Result<ExtractedDriver, DriverError> {
    if zip_bytes.len() < 22 {
        return Err(DriverError::ZipUnsafe);
    }
    // Locate End of Central Directory (EOCD) scanning backwards up to 65557 bytes.
    let min_pos = zip_bytes.len().saturating_sub(65_557);
    let mut eocd_pos = None;
    for pos in (min_pos..=zip_bytes.len() - 22).rev() {
        if read_u32(zip_bytes, pos)? == SIG_EOCD {
            eocd_pos = Some(pos);
            break;
        }
    }
    let eocd = eocd_pos.ok_or(DriverError::ZipUnsafe)?;
    let entry_count = usize::from(read_u16(zip_bytes, eocd + 10)?);
    let cd_size = read_u32(zip_bytes, eocd + 12)? as usize;
    let cd_offset = read_u32(zip_bytes, eocd + 16)? as usize;

    if entry_count == 0 || entry_count > MAX_ENTRY_COUNT {
        return Err(DriverError::ZipUnsafe);
    }
    let cd_end = cd_offset
        .checked_add(cd_size)
        .ok_or(DriverError::ZipUnsafe)?;
    if cd_end > zip_bytes.len() {
        return Err(DriverError::ZipUnsafe);
    }

    let mut cursor = cd_offset;
    let mut total_uncompressed: u64 = 0;
    let mut seen_names: HashSet<String> = HashSet::with_capacity(entry_count);
    let mut members: Vec<(String, Vec<u8>)> = Vec::with_capacity(entry_count);
    let mut meta_json_text: Option<String> = None;

    for _ in 0..entry_count {
        if cursor + 46 > cd_end || read_u32(zip_bytes, cursor)? != SIG_CDFH {
            return Err(DriverError::ZipUnsafe);
        }
        let version_made_by = read_u16(zip_bytes, cursor + 4)?;
        let flags = read_u16(zip_bytes, cursor + 8)?;
        let method = read_u16(zip_bytes, cursor + 10)?;
        let cdfh_crc32 = read_u32(zip_bytes, cursor + 16)?;
        let comp_size = read_u32(zip_bytes, cursor + 20)? as usize;
        let uncomp_size = u64::from(read_u32(zip_bytes, cursor + 24)?);
        let name_len = usize::from(read_u16(zip_bytes, cursor + 28)?);
        let extra_len = usize::from(read_u16(zip_bytes, cursor + 30)?);
        let comment_len = usize::from(read_u16(zip_bytes, cursor + 32)?);
        let ext_attr = read_u32(zip_bytes, cursor + 38)?;
        let lfh_offset = read_u32(zip_bytes, cursor + 42)? as usize;

        let name_start = cursor + 46;
        let name_end = name_start + name_len;
        if name_end > cd_end {
            return Err(DriverError::ZipUnsafe);
        }
        let name = core::str::from_utf8(&zip_bytes[name_start..name_end])
            .map_err(|_| DriverError::ZipUnsafe)?;

        cursor = name_end + extra_len + comment_len;

        // Reject symlinks (Unix external attributes in upper 16 bits when version_made_by host == 3).
        let unix_mode = ((ext_attr >> 16) & 0xffff) as u16;
        let host_os = version_made_by >> 8;
        if (host_os == 3 || unix_mode != 0) && (unix_mode & UNIX_IFMT_MASK) == UNIX_IFLNK {
            return Err(DriverError::ZipUnsafe);
        }

        // Skip explicit directory entries after validating path safety.
        if name.ends_with('/') {
            let trimmed = name.trim_end_matches('/');
            if !trimmed.is_empty() && !is_safe_zip_member_path(trimmed) {
                return Err(DriverError::ZipUnsafe);
            }
            continue;
        }

        if !is_safe_zip_member_path(name) {
            return Err(DriverError::ZipUnsafe);
        }
        // Reject duplicate member names (prevents TOCTOU ELF-validation bypass, AS-2).
        if !seen_names.insert(name.to_owned()) {
            return Err(DriverError::ZipUnsafe);
        }

        total_uncompressed = total_uncompressed
            .checked_add(uncomp_size)
            .ok_or(DriverError::ZipUnsafe)?;
        if total_uncompressed > MAX_UNCOMPRESSED_BYTES {
            return Err(DriverError::ZipUnsafe);
        }

        // Parse Local File Header and verify consistency with Central Directory.
        if lfh_offset + 30 > zip_bytes.len() || read_u32(zip_bytes, lfh_offset)? != SIG_LFH {
            return Err(DriverError::ZipUnsafe);
        }
        let lfh_flags = read_u16(zip_bytes, lfh_offset + 6)?;
        let lfh_crc32 = read_u32(zip_bytes, lfh_offset + 14)?;
        let lfh_name_len = usize::from(read_u16(zip_bytes, lfh_offset + 26)?);
        let lfh_extra_len = usize::from(read_u16(zip_bytes, lfh_offset + 28)?);
        let lfh_name_end = lfh_offset
            .checked_add(30)
            .and_then(|v| v.checked_add(lfh_name_len))
            .ok_or(DriverError::ZipUnsafe)?;
        if lfh_name_end > zip_bytes.len() {
            return Err(DriverError::ZipUnsafe);
        }
        let lfh_name = core::str::from_utf8(&zip_bytes[lfh_offset + 30..lfh_name_end])
            .map_err(|_| DriverError::ZipUnsafe)?;
        if lfh_name != name {
            return Err(DriverError::ZipUnsafe);
        }

        let data_start = lfh_name_end
            .checked_add(lfh_extra_len)
            .ok_or(DriverError::ZipUnsafe)?;
        let data_end = data_start
            .checked_add(comp_size)
            .ok_or(DriverError::ZipUnsafe)?;
        if data_end > zip_bytes.len() {
            return Err(DriverError::ZipUnsafe);
        }
        let comp_slice = &zip_bytes[data_start..data_end];

        #[allow(clippy::cast_possible_truncation)]
        let remaining_budget = (MAX_UNCOMPRESSED_BYTES
            .saturating_sub(total_uncompressed.saturating_sub(uncomp_size)))
            as usize;

        let payload = match method {
            METHOD_STORED => {
                if comp_slice.len() as u64 != uncomp_size || comp_slice.len() > remaining_budget {
                    return Err(DriverError::ZipUnsafe);
                }
                comp_slice.to_vec()
            }
            METHOD_DEFLATE => {
                let inflated = inflate_raw(comp_slice, remaining_budget)
                    .map_err(|_| DriverError::ZipUnsafe)?;
                if inflated.len() as u64 != uncomp_size {
                    return Err(DriverError::ZipUnsafe);
                }
                inflated
            }
            _ => return Err(DriverError::ZipUnsafe),
        };

        // Verify IEEE 802.3 CRC-32 in memory before any disk I/O (CR-m7).
        let actual_crc = crc32_ieee(&payload);
        if actual_crc != cdfh_crc32 {
            return Err(DriverError::ZipUnsafe);
        }
        if ((flags | lfh_flags) & FLAG_DATA_DESCRIPTOR) == 0 && lfh_crc32 != cdfh_crc32 {
            return Err(DriverError::ZipUnsafe);
        }

        if name == "meta.json" {
            meta_json_text = String::from_utf8(payload.clone()).ok();
        }
        members.push((name.to_owned(), payload));
    }

    let meta_lib = meta_json_text
        .as_deref()
        .and_then(|j| extract_json_string(j, "libraryName"))
        .filter(|s| is_safe_so_basename(s));
    let meta_name = meta_json_text
        .as_deref()
        .and_then(|j| extract_json_string(j, "name"));
    let meta_driver_version = meta_json_text
        .as_deref()
        .and_then(|j| extract_json_string(j, "driverVersion"));

    let so_members: Vec<&(String, Vec<u8>)> = members
        .iter()
        .filter(|(n, _)| is_safe_so_basename(n))
        .collect();

    // Select entry library: prefer meta.json libraryName, then vulkan.ad08xx.so / libvulkan_freedreno.so, then sole .so.
    let chosen = if let Some(ref target) = meta_lib {
        so_members.iter().copied().find(|(n, _)| n == target)
    } else {
        so_members
            .iter()
            .copied()
            .find(|(n, _)| n == "vulkan.ad08xx.so" || n == "libvulkan_freedreno.so")
            .or_else(|| {
                if so_members.len() == 1 {
                    so_members.first().copied()
                } else {
                    None
                }
            })
    };

    let Some((entry_name, entry_bytes)) = chosen else {
        return Err(DriverError::ElfInvalid);
    };
    if !is_valid_aarch64_elf(entry_bytes) {
        return Err(DriverError::ElfInvalid);
    }

    // All in-memory validation passed! Extract into a fresh 0o700 staging directory, then atomically rename.
    let parent_dir = dest_dir.parent().ok_or(DriverError::InvalidArg)?;
    fs::create_dir_all(parent_dir).map_err(|_| DriverError::IoError)?;
    let seq = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
    let staging_name = format!(".staging-{}-{seq}", std::process::id());
    let staging_dir = parent_dir.join(staging_name);
    if staging_dir.exists() {
        let _ = fs::remove_dir_all(&staging_dir);
    }
    create_dir_0700(&staging_dir)?;

    let write_res: Result<(), DriverError> = (|| {
        for (name, payload) in &members {
            let out_path = staging_dir.join(name);
            if let Some(p) = out_path.parent() {
                if p != staging_dir {
                    fs::create_dir_all(p).map_err(|_| DriverError::IoError)?;
                }
            }
            let is_so = is_safe_so_basename(name);
            write_file_nofollow(&out_path, payload, is_so)?;
        }
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(e);
    }

    if dest_dir.exists() {
        // Remove previous driver directory before atomic rename of staging_dir.
        if fs::remove_dir_all(dest_dir).is_err() {
            let _ = fs::remove_dir_all(&staging_dir);
            return Err(DriverError::IoError);
        }
    }
    if fs::rename(&staging_dir, dest_dir).is_err() {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(DriverError::IoError);
    }

    Ok(ExtractedDriver {
        entry_library_name: entry_name.clone(),
        entry_library_path: dest_dir.join(entry_name),
        meta_name,
        meta_driver_version,
        total_uncompressed_bytes: total_uncompressed,
    })
}
