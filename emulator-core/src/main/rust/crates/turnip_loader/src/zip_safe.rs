//! Safe pure-Rust ZIP extractor + ELF64 `EM_AARCH64` validator for Turnip driver packages.

use std::fs;
use std::path::{Path, PathBuf};

use crate::inflate::inflate_raw;
use crate::{DriverError, MAX_ENTRY_COUNT, MAX_UNCOMPRESSED_BYTES};

const SIG_EOCD: u32 = 0x0605_4b50;
const SIG_CDFH: u32 = 0x0201_4b50;
const SIG_LFH: u32 = 0x0403_4b50;
const METHOD_STORED: u16 = 0;
const METHOD_DEFLATE: u16 = 8;

/// Unix file type mask for symlinks in ZIP external attributes.
const UNIX_IFMT_MASK: u16 = 0o170_000;
const UNIX_IFLNK: u16 = 0o120_000;

/// ELF constants for `AArch64` shared objects.
const ELF_MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];
const ELFCLASS64: u8 = 2;
const ELFDATA2LSB: u8 = 1;
const ET_DYN: u16 = 3;
const EM_AARCH64: u16 = 183;

/// Validates a ZIP member path against Zip-Slip traversal (`FR-DRV-3`).
#[must_use]
pub fn is_safe_zip_member_path(path: &str) -> bool {
    if path.is_empty()
        || path.starts_with('/')
        || path.starts_with('\\')
        || path.contains('\0')
        || path.contains(':')
    {
        return false;
    }
    !path.split(['/', '\\']).any(|seg| seg == ".." || seg == ".")
}

/// Validates that `bytes` begins with a valid 64-bit little-endian `AArch64` shared object ELF header.
#[must_use]
pub fn is_valid_aarch64_elf(bytes: &[u8]) -> bool {
    if bytes.len() < 24 {
        return false;
    }
    if bytes[0..4] != ELF_MAGIC {
        return false;
    }
    if bytes[4] != ELFCLASS64 || bytes[5] != ELFDATA2LSB {
        return false;
    }
    let e_type = u16::from_le_bytes([bytes[16], bytes[17]]);
    let e_machine = u16::from_le_bytes([bytes[18], bytes[19]]);
    e_type == ET_DYN && e_machine == EM_AARCH64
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

/// Safely extracts a Turnip `AdrenoTools` ZIP into `dest_dir`, enforcing all `driver-manifest.schema.json` limits.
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

    fs::create_dir_all(dest_dir).map_err(|_| DriverError::IoError)?;

    let mut cursor = cd_offset;
    let mut total_uncompressed: u64 = 0;
    let mut meta_json_text: Option<String> = None;
    let mut extracted_so_files: Vec<(String, PathBuf, Vec<u8>)> = Vec::new();

    for _ in 0..entry_count {
        if cursor + 46 > cd_end || read_u32(zip_bytes, cursor)? != SIG_CDFH {
            return Err(DriverError::ZipUnsafe);
        }
        let version_made_by = read_u16(zip_bytes, cursor + 4)?;
        let method = read_u16(zip_bytes, cursor + 10)?;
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

        total_uncompressed = total_uncompressed
            .checked_add(uncomp_size)
            .ok_or(DriverError::ZipUnsafe)?;
        if total_uncompressed > MAX_UNCOMPRESSED_BYTES {
            return Err(DriverError::ZipUnsafe);
        }

        // Parse Local File Header.
        if lfh_offset + 30 > zip_bytes.len() || read_u32(zip_bytes, lfh_offset)? != SIG_LFH {
            return Err(DriverError::ZipUnsafe);
        }
        let lfh_name_len = usize::from(read_u16(zip_bytes, lfh_offset + 26)?);
        let lfh_extra_len = usize::from(read_u16(zip_bytes, lfh_offset + 28)?);
        let data_start = lfh_offset + 30 + lfh_name_len + lfh_extra_len;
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

        let out_path = dest_dir.join(name);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|_| DriverError::IoError)?;
        }
        fs::write(&out_path, &payload).map_err(|_| DriverError::IoError)?;

        if name == "meta.json" {
            meta_json_text = String::from_utf8(payload).ok();
        } else if Path::new(name)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("so"))
        {
            extracted_so_files.push((name.to_owned(), out_path, payload));
        }
    }

    let meta_lib = meta_json_text
        .as_deref()
        .and_then(|j| extract_json_string(j, "libraryName"))
        .filter(|s| {
            is_safe_zip_member_path(s)
                && Path::new(s)
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("so"))
        });
    let meta_name = meta_json_text
        .as_deref()
        .and_then(|j| extract_json_string(j, "name"));
    let meta_driver_version = meta_json_text
        .as_deref()
        .and_then(|j| extract_json_string(j, "driverVersion"));

    // Select entry library: prefer meta.json libraryName, then libvulkan_freedreno.so, then sole .so.
    let chosen = if let Some(ref target) = meta_lib {
        extracted_so_files.iter().find(|(n, _, _)| n == target)
    } else {
        extracted_so_files
            .iter()
            .find(|(n, _, _)| n == "libvulkan_freedreno.so")
            .or_else(|| {
                if extracted_so_files.len() == 1 {
                    extracted_so_files.first()
                } else {
                    None
                }
            })
    };

    let Some((entry_name, entry_path, entry_bytes)) = chosen else {
        return Err(DriverError::ElfInvalid);
    };
    if !is_valid_aarch64_elf(entry_bytes) {
        return Err(DriverError::ElfInvalid);
    }

    Ok(ExtractedDriver {
        entry_library_name: entry_name.clone(),
        entry_library_path: entry_path.clone(),
        meta_name,
        meta_driver_version,
        total_uncompressed_bytes: total_uncompressed,
    })
}
