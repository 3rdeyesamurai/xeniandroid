//! Safe pure-Rust ZIP extractor + full ELF64 `EM_AARCH64` validator for Turnip driver packages.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::inflate::inflate_raw;
use crate::meta_json::{parse_meta_json, strip_invisible, MetaJson};
use crate::sha256::sha256_hex;
use crate::{record_load_error, DriverError, MAX_ENTRY_COUNT, MAX_UNCOMPRESSED_BYTES};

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
const PT_DYNAMIC: u32 = 2;
const PT_GNU_STACK: u32 = 0x6474_e551;
const PF_X: u32 = 1;
const PF_W: u32 = 2;
/// Android 15/16 16 KiB page alignment requirement for `PT_LOAD` segments (`GATE-C4`).
const REQUIRED_LOAD_ALIGN: u64 = 0x4000;
const ELF64_SHDR_SIZE: usize = 64;
const ELF64_SYM_SIZE: usize = 24;
const ELF64_DYN_SIZE: usize = 16;
const SHT_DYNAMIC: u32 = 6;
const SHT_DYNSYM: u32 = 11;
const SHN_UNDEF: u16 = 0;
const DT_NULL: u64 = 0;
const DT_NEEDED: u64 = 1;
const DT_STRTAB: u64 = 5;
const DT_SYMTAB: u64 = 6;
const DT_STRSZ: u64 = 10;
const DT_SYMENT: u64 = 11;
const DT_TEXTREL: u64 = 22;
const DT_FLAGS: u64 = 30;
const DF_TEXTREL: u64 = 0x4;

/// Libraries a Turnip HAL module may need (ADR-0013 decision 4.2): exactly what the bundled
/// package's library needs. `libvulkan.so` is not one.
pub const ALLOWED_DT_NEEDED: [&str; 9] = [
    "libc.so",
    "libm.so",
    "libdl.so",
    "liblog.so",
    "libz.so",
    "libsync.so",
    "libcutils.so",
    "libhardware.so",
    "libnativewindow.so",
];
/// `meta.json` `name` and `driverVersion` are shown, never trusted: at most this many bytes.
const MAX_META_DISPLAY_BYTES: usize = 128;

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
/// segments none of which is both writable and executable, and exactly one `PT_GNU_STACK`,
/// non-executable (`CR-m7` / `AS-2`).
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
    let mut stack_count = 0usize;
    for i in 0..usize::from(e_phnum) {
        let off = phoff + i * ELF64_PHDR_SIZE;
        let (Some(p_type), Some(p_flags), Some(p_offset), Some(p_filesz), Some(p_align)) = (
            le_u32(bytes, off),
            le_u32(bytes, off + 4),
            le_u64(bytes, off + 8),
            le_u64(bytes, off + 32),
            le_u64(bytes, off + 48),
        ) else {
            return false;
        };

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
            if p_flags & (PF_W | PF_X) == (PF_W | PF_X) {
                // A writable and executable mapping (W^X violation).
                return false;
            }
        } else if p_type == PT_GNU_STACK {
            stack_count += 1;
            if p_flags & PF_X != 0 {
                // Reject executable stack (W^X / NX violation).
                return false;
            }
        }
    }

    // Without PT_GNU_STACK the loader may map an executable stack.
    load_count > 0 && stack_count == 1
}

fn le_u16(b: &[u8], off: usize) -> Option<u16> {
    let s = b.get(off..off.checked_add(2)?)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

fn le_u32(b: &[u8], off: usize) -> Option<u32> {
    let s = b.get(off..off.checked_add(4)?)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn le_u64(b: &[u8], off: usize) -> Option<u64> {
    let s = b.get(off..off.checked_add(8)?)?;
    let mut a = [0u8; 8];
    a.copy_from_slice(s);
    Some(u64::from_le_bytes(a))
}

#[derive(Clone, Copy)]
struct SectionHeader {
    kind: u32,
    offset: u64,
    size: u64,
    link: u32,
    entsize: u64,
}

fn section_header(elf: &[u8], index: usize) -> Option<SectionHeader> {
    let shoff = usize::try_from(le_u64(elf, 0x28)?).ok()?;
    let at = shoff.checked_add(index.checked_mul(ELF64_SHDR_SIZE)?)?;
    Some(SectionHeader {
        kind: le_u32(elf, at.checked_add(4)?)?,
        offset: le_u64(elf, at.checked_add(24)?)?,
        size: le_u64(elf, at.checked_add(32)?)?,
        link: le_u32(elf, at.checked_add(40)?)?,
        entsize: le_u64(elf, at.checked_add(56)?)?,
    })
}

fn file_range(elf: &[u8], offset: u64, size: u64) -> Option<&[u8]> {
    let start = usize::try_from(offset).ok()?;
    let end = start.checked_add(usize::try_from(size).ok()?)?;
    elf.get(start..end)
}

#[derive(Clone, Copy)]
struct ProgramHeader {
    kind: u32,
    offset: u64,
    vaddr: u64,
    filesz: u64,
}

fn program_headers(elf: &[u8]) -> Option<Vec<ProgramHeader>> {
    let phoff = usize::try_from(le_u64(elf, 0x20)?).ok()?;
    let phnum = usize::from(le_u16(elf, 0x38)?);
    (0..phnum)
        .map(|i| {
            let at = phoff.checked_add(i.checked_mul(ELF64_PHDR_SIZE)?)?;
            Some(ProgramHeader {
                kind: le_u32(elf, at)?,
                offset: le_u64(elf, at.checked_add(8)?)?,
                vaddr: le_u64(elf, at.checked_add(16)?)?,
                filesz: le_u64(elf, at.checked_add(32)?)?,
            })
        })
        .collect()
}

/// The file offset the loader reads `len` bytes at `vaddr` from: they must lie in the file-backed
/// part of one `PT_LOAD` segment.
fn file_offset_of(phdrs: &[ProgramHeader], vaddr: u64, len: u64) -> Option<u64> {
    let end = vaddr.checked_add(len)?;
    phdrs.iter().filter(|p| p.kind == PT_LOAD).find_map(|p| {
        let seg_end = p.vaddr.checked_add(p.filesz)?;
        (vaddr >= p.vaddr && end <= seg_end).then_some(())?;
        (vaddr - p.vaddr).checked_add(p.offset)
    })
}

fn c_str_at(table: &[u8], offset: u64) -> Option<&str> {
    let rest = table.get(usize::try_from(offset).ok()?..)?;
    let len = rest.iter().position(|&b| b == 0)?;
    core::str::from_utf8(&rest[..len]).ok()
}

/// What the dynamic section of a driver library declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HalModuleSymbols {
    /// The library defines (not merely references) the dynamic symbol `HMI`.
    pub defines_hmi: bool,
    /// `DT_NEEDED` entries in file order.
    pub needed: Vec<String>,
}

/// Reads the dynamic table and symbols the way the loader does: through `PT_DYNAMIC`,
/// `DT_SYMTAB` and `DT_STRTAB`, translated from virtual addresses to file offsets, and refuses a
/// library whose `.dynamic`, `.dynsym` or `.dynstr` sections describe anything else.
///
/// # Errors
/// A reason when the file has no section headers, no dynamic symbol table, a table that points
/// outside the file, section and program headers that disagree on the dynamic table, or text
/// relocations.
pub fn read_hal_module_symbols(elf: &[u8]) -> Result<HalModuleSymbols, &'static str> {
    const MALFORMED: &str = "has a malformed section table";
    const DISAGREE: &str = "has section and program headers that disagree on the dynamic table";
    const TEXTREL: &str = "has text relocations (DT_TEXTREL)";
    let shoff = le_u64(elf, 0x28).ok_or(MALFORMED)?;
    let shentsize = le_u16(elf, 0x3A).ok_or(MALFORMED)?;
    let shnum = usize::from(le_u16(elf, 0x3C).ok_or(MALFORMED)?);
    if shoff == 0 || shnum == 0 {
        return Err("has no section headers");
    }
    if usize::from(shentsize) != ELF64_SHDR_SIZE {
        return Err(MALFORMED);
    }
    let headers: Vec<SectionHeader> = (0..shnum)
        .map(|i| section_header(elf, i))
        .collect::<Option<_>>()
        .ok_or(MALFORMED)?;
    let linked_offset = |sh: SectionHeader| {
        usize::try_from(sh.link)
            .ok()
            .and_then(|i| headers.get(i))
            .map(|strtab| strtab.offset)
            .ok_or(MALFORMED)
    };
    let mut dynsyms = headers.iter().filter(|sh| sh.kind == SHT_DYNSYM);
    let dynsym = match (dynsyms.next(), dynsyms.next()) {
        (Some(&sh), None) => sh,
        (None, _) => return Err("has no dynamic symbol table"),
        (Some(_), Some(_)) => return Err("has more than one dynamic symbol table"),
    };
    if dynsym.entsize != ELF64_SYM_SIZE as u64 {
        return Err(MALFORMED);
    }

    // The loader never reads section headers, so a library whose sections describe a different
    // dynamic table than its program headers is refused rather than checked twice.
    let phdrs = program_headers(elf).ok_or("has a malformed program header table")?;
    let mut segments = phdrs.iter().filter(|p| p.kind == PT_DYNAMIC);
    let (Some(segment), None) = (segments.next(), segments.next()) else {
        return Err("does not have exactly one dynamic segment");
    };
    if file_offset_of(&phdrs, segment.vaddr, segment.filesz) != Some(segment.offset) {
        return Err(DISAGREE);
    }
    let mut sections = headers.iter().filter(|sh| sh.kind == SHT_DYNAMIC);
    let (Some(&section), None) = (sections.next(), sections.next()) else {
        return Err(DISAGREE);
    };
    if section.offset != segment.offset || section.size != segment.filesz {
        return Err(DISAGREE);
    }
    let entries = file_range(elf, segment.offset, segment.filesz).ok_or(MALFORMED)?;

    let mut needed_at = Vec::new();
    let (mut strtab, mut strsz, mut symtab, mut syment) = (None, None, None, None);
    for dyn_entry in entries.chunks_exact(ELF64_DYN_SIZE) {
        let tag = le_u64(dyn_entry, 0).ok_or(MALFORMED)?;
        let value = le_u64(dyn_entry, 8).ok_or(MALFORMED)?;
        match tag {
            DT_NULL => break,
            DT_NEEDED => needed_at.push(value),
            DT_STRTAB => strtab = Some(value),
            DT_STRSZ => strsz = Some(value),
            DT_SYMTAB => symtab = Some(value),
            DT_SYMENT => syment = Some(value),
            DT_TEXTREL => return Err(TEXTREL),
            DT_FLAGS if value & DF_TEXTREL != 0 => return Err(TEXTREL),
            _ => {}
        }
    }
    let (Some(strtab), Some(strsz), Some(symtab)) = (strtab, strsz, symtab) else {
        return Err("has no dynamic symbol or string table in its dynamic segment");
    };
    if syment.is_some_and(|size| size != ELF64_SYM_SIZE as u64) {
        return Err(MALFORMED);
    }
    // The loader resolves HMI through DT_SYMTAB and DT_STRTAB; .dynsym only supplies the count.
    let names_at = file_offset_of(&phdrs, strtab, strsz).ok_or(MALFORMED)?;
    let symbols_at = file_offset_of(&phdrs, symtab, dynsym.size).ok_or(DISAGREE)?;
    if symbols_at != dynsym.offset
        || linked_offset(section)? != names_at
        || linked_offset(dynsym)? != names_at
    {
        return Err(DISAGREE);
    }
    let names = file_range(elf, names_at, strsz).ok_or(MALFORMED)?;
    let symbols = file_range(elf, symbols_at, dynsym.size).ok_or(MALFORMED)?;

    let mut defines_hmi = false;
    for sym in symbols.chunks_exact(ELF64_SYM_SIZE) {
        let name = le_u32(sym, 0).ok_or(MALFORMED)?;
        let shndx = le_u16(sym, 6).ok_or(MALFORMED)?;
        if shndx != SHN_UNDEF && c_str_at(names, u64::from(name)) == Some("HMI") {
            defines_hmi = true;
        }
    }
    let mut needed = Vec::with_capacity(needed_at.len());
    for at in needed_at {
        needed.push(c_str_at(names, at).ok_or(MALFORMED)?.to_owned());
    }
    Ok(HalModuleSymbols {
        defines_hmi,
        needed,
    })
}

/// Checks that `elf` has the shape of a Turnip Vulkan HAL module: it defines `HMI` and needs only
/// libraries from `ALLOWED_DT_NEEDED` (ADR-0013 decision 4.2).
///
/// # Errors
/// The reason, naming the library `name` and the offending symbol or entry.
pub fn check_hal_module(name: &str, elf: &[u8]) -> Result<(), String> {
    let symbols =
        read_hal_module_symbols(elf).map_err(|why| format!("driver library {name} {why}"))?;
    if !symbols.defines_hmi {
        return Err(format!(
            "driver library {name} does not define the dynamic symbol HMI, so it is not a Vulkan HAL module"
        ));
    }
    for dep in &symbols.needed {
        if dep == "libvulkan.so" {
            return Err(format!(
                "driver library {name} needs libvulkan.so; a Turnip HAL module must not load the Vulkan loader"
            ));
        }
        if !ALLOWED_DT_NEEDED.contains(&dep.as_str()) {
            return Err(format!(
                "driver library {name} needs {dep}, which is not on the allowed dependency list"
            ));
        }
    }
    Ok(())
}

/// Records `reason` for `xe_rt_last_error` and returns `err`.
fn refuse(err: DriverError, reason: String) -> DriverError {
    record_load_error(reason);
    err
}

/// Drops control and format characters from `s`, then cuts it to at most
/// `MAX_META_DISPLAY_BYTES` bytes on a character boundary.
#[must_use]
pub fn sanitize_display(s: &str) -> String {
    let mut s = strip_invisible(s);
    if s.len() > MAX_META_DISPLAY_BYTES {
        let mut end = MAX_META_DISPLAY_BYTES;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s.truncate(end);
    }
    s
}

fn read_u16(b: &[u8], off: usize) -> Result<u16, DriverError> {
    le_u16(b, off).ok_or(DriverError::ZipUnsafe)
}

fn read_u32(b: &[u8], off: usize) -> Result<u32, DriverError> {
    le_u32(b, off).ok_or(DriverError::ZipUnsafe)
}

/// Bytes of a member searched for an embedded ELF header.
const ELF_SCAN_BYTES: usize = 64 * 1024;
const UNIX_EXEC_BITS: u16 = 0o111;

/// True when a member counts as a shared library for the single-library rule: its name ends in
/// `.so` (any case, any directory), its Unix mode has an execute bit, or the ELF magic appears at
/// a 4-aligned offset within its first 64 KiB.
fn looks_like_library(name: &str, unix_mode: u16, payload: &[u8]) -> bool {
    let scan = &payload[..payload.len().min(ELF_SCAN_BYTES)];
    name.to_ascii_lowercase().ends_with(".so")
        || unix_mode & UNIX_EXEC_BITS != 0
        || scan.chunks(4).any(|window| window.starts_with(&ELF_MAGIC))
}

/// The End of Central Directory record: the only `PK\5\6` in the last 64 KiB + 22 bytes whose
/// comment runs exactly to the end of the file and whose central directory ends before it.
fn find_eocd(zip: &[u8]) -> Result<usize, DriverError> {
    let last = zip.len().checked_sub(22).ok_or(DriverError::ZipUnsafe)?;
    let min_pos = zip.len().saturating_sub(65_557);
    let mut found = None;
    for pos in (min_pos..=last).rev() {
        if read_u32(zip, pos)? != SIG_EOCD {
            continue;
        }
        let comment_len = usize::from(read_u16(zip, pos + 20)?);
        let cd_size = read_u32(zip, pos + 12)? as usize;
        let cd_offset = read_u32(zip, pos + 16)? as usize;
        let cd_before = cd_offset.checked_add(cd_size).is_some_and(|end| end <= pos);
        if comment_len != last - pos || !cd_before {
            continue;
        }
        if found.is_some() {
            return Err(refuse(
                DriverError::ZipUnsafe,
                "package has more than one end-of-central-directory record".to_owned(),
            ));
        }
        found = Some(pos);
    }
    found.ok_or(DriverError::ZipUnsafe)
}

/// Extracted metadata from an `AdrenoTools` driver ZIP.
#[derive(Debug, Clone)]
pub struct ExtractedDriver {
    pub entry_library_name: String,
    pub entry_library_path: PathBuf,
    /// SHA-256 of the entry library itself (lower-case hex), re-checked before every load.
    pub library_sha256: String,
    pub meta_name: Option<String>,
    pub meta_driver_version: Option<String>,
    pub total_uncompressed_bytes: u64,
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
    let eocd = find_eocd(zip_bytes)?;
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
    let mut meta: Option<MetaJson> = None;
    let mut library_count = 0usize;
    let duplicate = || {
        refuse(
            DriverError::ZipUnsafe,
            "package contains two entries whose names differ only in case or are the same"
                .to_owned(),
        )
    };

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
            return Err(refuse(
                DriverError::ZipUnsafe,
                "package contains a symbolic link".to_owned(),
            ));
        }

        let unsafe_path = || {
            refuse(
                DriverError::ZipUnsafe,
                "package contains an entry whose path is absolute or leaves the driver directory"
                    .to_owned(),
            )
        };
        // Names are compared case-insensitively and without a directory's trailing slash, so no
        // two entries can land on one path on a case-insensitive file system (AS-2).
        let trimmed = name.trim_end_matches('/');
        if !trimmed.is_empty() && !seen_names.insert(trimmed.to_lowercase()) {
            return Err(duplicate());
        }
        // Skip explicit directory entries after validating path safety.
        if name.ends_with('/') {
            if !trimmed.is_empty() && !is_safe_zip_member_path(trimmed) {
                return Err(unsafe_path());
            }
            continue;
        }

        if !is_safe_zip_member_path(name) {
            return Err(unsafe_path());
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
            let text = core::str::from_utf8(&payload).map_err(|_| {
                refuse(
                    DriverError::ElfInvalid,
                    "meta.json is not UTF-8 text".to_owned(),
                )
            })?;
            meta = Some(
                parse_meta_json(text)
                    .map_err(|why| refuse(DriverError::ElfInvalid, format!("meta.json {why}")))?,
            );
        }
        library_count += usize::from(looks_like_library(name, unix_mode, &payload));
        members.push((name.to_owned(), payload));
    }
    if cursor != cd_end {
        return Err(refuse(
            DriverError::ZipUnsafe,
            "package central directory has bytes its entries do not account for".to_owned(),
        ));
    }

    // A package with meta.json must name its entry library there (ADR-0013 decision 4.4).
    let meta_lib = match meta.as_ref() {
        Some(json) => match json.string("libraryName") {
            Some(lib) if is_safe_so_basename(lib) && !lib.contains('/') => Some(lib.to_owned()),
            Some(lib) => {
                return Err(refuse(
                    DriverError::ElfInvalid,
                    format!(
                        "meta.json libraryName \"{}\" is not a plain shared-library file name",
                        sanitize_display(lib)
                    ),
                ))
            }
            None => {
                return Err(refuse(
                    DriverError::ElfInvalid,
                    "meta.json has no libraryName naming the driver library".to_owned(),
                ))
            }
        },
        None => None,
    };
    let meta_display = |key: &str| {
        meta.as_ref()
            .and_then(|j| j.string(key))
            .map(sanitize_display)
            .filter(|s| !s.is_empty())
    };
    let meta_name = meta_display("name");
    let meta_driver_version = meta_display("driverVersion");

    // The driver namespace searches the driver directory, so a second library there could be
    // loaded by name (ADR-0013 decision 4.1).
    if library_count > 1 {
        return Err(refuse(
            DriverError::ElfInvalid,
            "package carries more than one shared library; only single-library Turnip packages are supported"
                .to_owned(),
        ));
    }

    let so_members: Vec<&(String, Vec<u8>)> = members
        .iter()
        .filter(|(n, _)| is_safe_so_basename(n))
        .collect();

    // Select entry library: prefer meta.json libraryName, then vulkan.ad08xx.so / libvulkan_freedreno.so, then sole .so.
    let chosen = if let Some(ref target) = meta_lib {
        let found = so_members.iter().copied().find(|(n, _)| n == target);
        if found.is_none() {
            return Err(refuse(
                DriverError::ElfInvalid,
                format!(
                    "meta.json libraryName \"{target}\" is not the entry library of the package"
                ),
            ));
        }
        found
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
        return Err(refuse(
            DriverError::ElfInvalid,
            "package has no driver library".to_owned(),
        ));
    };
    // libadrenotools loads the driver by file name from the driver directory.
    if entry_name.contains('/') {
        return Err(refuse(
            DriverError::ElfInvalid,
            format!("driver library {entry_name} is not at the top level of the package"),
        ));
    }
    if !is_valid_aarch64_elf(entry_bytes) {
        return Err(refuse(
            DriverError::ElfInvalid,
            format!(
                "driver library {entry_name} is not an arm64 shared library with 16 KiB aligned, never writable-and-executable segments and exactly one non-executable stack (PT_GNU_STACK)"
            ),
        ));
    }
    check_hal_module(entry_name, entry_bytes)
        .map_err(|why| refuse(DriverError::ElfInvalid, why))?;
    let library_sha256 = sha256_hex(entry_bytes);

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
        library_sha256,
        meta_name,
        meta_driver_version,
        total_uncompressed_bytes: total_uncompressed,
    })
}

/// Synthetic ZIP and ELF builders for the crate's tests (no real driver needed).
#[cfg(test)]
#[allow(clippy::cast_possible_truncation)]
pub(crate) mod test_support {
    use super::crc32_ieee;

    /// Serializes tests that set or read the process-wide refusal reason.
    pub static REASON_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// A stored (uncompressed) ZIP of `(name, data, external attributes)` entries.
    pub fn stored_zip(entries: &[(&str, &[u8], u32)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for &(name, data, ext_attr) in entries {
            let lfh_off = out.len() as u32;
            let name_b = name.as_bytes();
            let sz = data.len() as u32;
            let crc = crc32_ieee(data);
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes()); // version needed
            out.extend_from_slice(&[0u8; 8]); // flags, stored, mtime, mdate
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&sz.to_le_bytes());
            out.extend_from_slice(&sz.to_le_bytes());
            out.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes()); // extra len
            out.extend_from_slice(name_b);
            out.extend_from_slice(data);

            cd.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            cd.extend_from_slice(&((3u16 << 8) | 0x0014u16).to_le_bytes()); // Unix
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&[0u8; 8]);
            cd.extend_from_slice(&crc.to_le_bytes());
            cd.extend_from_slice(&sz.to_le_bytes());
            cd.extend_from_slice(&sz.to_le_bytes());
            cd.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
            cd.extend_from_slice(&[0u8; 8]); // extra, comment, disk, internal attrs
            cd.extend_from_slice(&ext_attr.to_le_bytes());
            cd.extend_from_slice(&lfh_off.to_le_bytes());
            cd.extend_from_slice(name_b);
        }
        let cd_off = out.len() as u32;
        let cd_len = cd.len() as u32;
        out.extend_from_slice(&cd);
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&[0u8; 4]);
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_len.to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    fn align8(v: &mut Vec<u8>) {
        while !v.len().is_multiple_of(8) {
            v.push(0);
        }
    }

    /// Program header index of `PT_DYNAMIC` in `hal_elf` output.
    pub const DYNAMIC_PHDR: usize = 2;
    /// Section header index of `.dynamic` in `hal_elf` output.
    pub const DYNAMIC_SHDR: usize = 3;

    /// A 64-bit `AArch64` `ET_DYN` ELF with a 16 KiB `PT_LOAD` mapping the whole file at address
    /// 0, an NX `PT_GNU_STACK`, a `PT_DYNAMIC`, and section headers for `.dynstr`, `.dynsym` (with
    /// `HMI`, defined or undefined) and `.dynamic`.
    pub fn hal_elf(needed: &[&str], define_hmi: bool) -> Vec<u8> {
        hal_elf_with(needed, define_hmi, &[])
    }

    /// `hal_elf` with `extra` `(tag, value)` entries before `DT_NULL`.
    pub fn hal_elf_with(needed: &[&str], define_hmi: bool, extra: &[(u64, u64)]) -> Vec<u8> {
        let mut elf = vec![0u8; 64 + 56 * 3];
        elf[0..4].copy_from_slice(&[0x7f, b'E', b'L', b'F']);
        elf[4] = 2; // ELFCLASS64
        elf[5] = 1; // ELFDATA2LSB
        elf[6] = 1; // EV_CURRENT
        elf[16..18].copy_from_slice(&3u16.to_le_bytes()); // ET_DYN
        elf[18..20].copy_from_slice(&183u16.to_le_bytes()); // EM_AARCH64
        elf[20..24].copy_from_slice(&1u32.to_le_bytes());
        elf[32..40].copy_from_slice(&64u64.to_le_bytes()); // e_phoff
        elf[52..54].copy_from_slice(&64u16.to_le_bytes());
        elf[54..56].copy_from_slice(&56u16.to_le_bytes());
        elf[56..58].copy_from_slice(&3u16.to_le_bytes());

        let dynstr_off = elf.len();
        let mut dynstr = b"\0HMI\0".to_vec();
        let mut needed_offsets = Vec::new();
        for name in needed {
            needed_offsets.push(dynstr.len() as u64);
            dynstr.extend_from_slice(name.as_bytes());
            dynstr.push(0);
        }
        elf.extend_from_slice(&dynstr);
        align8(&mut elf);

        let dynsym_off = elf.len();
        elf.extend_from_slice(&[0u8; 24]); // STN_UNDEF
        let mut hmi = [0u8; 24];
        hmi[0..4].copy_from_slice(&1u32.to_le_bytes()); // "HMI"
        hmi[4] = 0x11; // STB_GLOBAL | STT_OBJECT
        let shndx: u16 = if define_hmi { 3 } else { 0 };
        hmi[6..8].copy_from_slice(&shndx.to_le_bytes());
        elf.extend_from_slice(&hmi);

        let dynamic_off = elf.len();
        let mut dyn_entry = |tag: u64, value: u64| {
            elf.extend_from_slice(&tag.to_le_bytes());
            elf.extend_from_slice(&value.to_le_bytes());
        };
        for &off in &needed_offsets {
            dyn_entry(1, off); // DT_NEEDED
        }
        dyn_entry(5, dynstr_off as u64); // DT_STRTAB
        dyn_entry(10, dynstr.len() as u64); // DT_STRSZ
        dyn_entry(6, dynsym_off as u64); // DT_SYMTAB
        dyn_entry(11, 24); // DT_SYMENT
        for &(tag, value) in extra {
            dyn_entry(tag, value);
        }
        dyn_entry(0, 0); // DT_NULL
        let dynamic_len = elf.len() - dynamic_off;

        align8(&mut elf);
        let shoff = elf.len();
        let mut section = |kind: u32, offset: usize, size: usize, link: u32, entsize: u64| {
            let mut sh = [0u8; 64];
            sh[4..8].copy_from_slice(&kind.to_le_bytes());
            sh[24..32].copy_from_slice(&(offset as u64).to_le_bytes());
            sh[32..40].copy_from_slice(&(size as u64).to_le_bytes());
            sh[40..44].copy_from_slice(&link.to_le_bytes());
            sh[56..64].copy_from_slice(&entsize.to_le_bytes());
            elf.extend_from_slice(&sh);
        };
        section(0, 0, 0, 0, 0);
        section(3, dynstr_off, dynstr.len(), 0, 0); // SHT_STRTAB
        section(11, dynsym_off, 48, 1, 24); // SHT_DYNSYM
        section(6, dynamic_off, dynamic_len, 1, 16); // SHT_DYNAMIC
        elf[0x28..0x30].copy_from_slice(&(shoff as u64).to_le_bytes());
        elf[0x3A..0x3C].copy_from_slice(&64u16.to_le_bytes());
        elf[0x3C..0x3E].copy_from_slice(&4u16.to_le_bytes());

        let total = elf.len() as u64;
        let p0 = 64;
        elf[p0..p0 + 4].copy_from_slice(&1u32.to_le_bytes()); // PT_LOAD
        elf[p0 + 4..p0 + 8].copy_from_slice(&5u32.to_le_bytes()); // PF_R | PF_X
        elf[p0 + 32..p0 + 40].copy_from_slice(&total.to_le_bytes()); // p_filesz
        elf[p0 + 48..p0 + 56].copy_from_slice(&0x4000u64.to_le_bytes());
        let p1 = 64 + 56;
        elf[p1..p1 + 4].copy_from_slice(&0x6474_e551u32.to_le_bytes()); // PT_GNU_STACK
        elf[p1 + 4..p1 + 8].copy_from_slice(&6u32.to_le_bytes()); // PF_R | PF_W
        let p2 = 64 + 56 * DYNAMIC_PHDR;
        elf[p2..p2 + 4].copy_from_slice(&2u32.to_le_bytes()); // PT_DYNAMIC
        elf[p2 + 4..p2 + 8].copy_from_slice(&6u32.to_le_bytes());
        for field in [8, 16, 24] {
            // p_offset, p_vaddr, p_paddr
            elf[p2 + field..p2 + field + 8].copy_from_slice(&(dynamic_off as u64).to_le_bytes());
        }
        for field in [32, 40] {
            // p_filesz, p_memsz
            elf[p2 + field..p2 + field + 8].copy_from_slice(&(dynamic_len as u64).to_le_bytes());
        }
        elf[p2 + 48..p2 + 56].copy_from_slice(&8u64.to_le_bytes());
        elf
    }

    /// Overwrites the 8-byte field at `field` of program header `index`.
    pub fn set_phdr_u64(elf: &mut [u8], index: usize, field: usize, value: u64) {
        let at = 64 + 56 * index + field;
        elf[at..at + 8].copy_from_slice(&value.to_le_bytes());
    }

    /// Reads the 8-byte field at `field` of program header `index`.
    pub fn phdr_u64(elf: &[u8], index: usize, field: usize) -> u64 {
        let at = 64 + 56 * index + field;
        u64::from_le_bytes(elf[at..at + 8].try_into().expect("8 bytes"))
    }

    /// A HAL module with the bundled driver's own dependency list.
    pub fn turnip_like_elf() -> Vec<u8> {
        hal_elf(
            &[
                "libcutils.so",
                "libhardware.so",
                "liblog.so",
                "libnativewindow.so",
                "libsync.so",
                "libm.so",
                "libz.so",
                "libdl.so",
                "libc.so",
            ],
            true,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{
        hal_elf, hal_elf_with, phdr_u64, set_phdr_u64, stored_zip, turnip_like_elf, DYNAMIC_PHDR,
        DYNAMIC_SHDR, REASON_LOCK,
    };
    use super::*;
    use crate::last_load_error;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("xf7-zip-safe-{tag}-{}", std::process::id()))
            .join("driver");
        let _ = fs::remove_dir_all(dir.parent().expect("parent"));
        dir
    }

    /// Extracts `zip`, expecting a refusal with `err` whose reason contains `needle`; nothing
    /// may be left on disk.
    fn assert_refused(tag: &str, zip: &[u8], err: DriverError, needle: &str) {
        let _serial = REASON_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dest = scratch(tag);
        crate::clear_load_error();
        assert_eq!(extract_driver_zip(zip, &dest).unwrap_err(), err, "{tag}");
        let reason = last_load_error();
        assert!(reason.contains(needle), "{tag}: {reason}");
        assert!(!dest.exists(), "{tag}: nothing extracted");
        let _ = fs::remove_dir_all(dest.parent().expect("parent"));
    }

    #[test]
    fn turnip_like_single_library_package_is_accepted_with_its_digest() {
        let elf = turnip_like_elf();
        let meta = br#"{"name":"Synthetic","driverVersion":"Vulkan 1.4","libraryName":"vulkan.ad08xx.so"}"#;
        let zip = stored_zip(&[("meta.json", meta, 0), ("vulkan.ad08xx.so", &elf, 0)]);
        let dest = scratch("accept");
        let got = extract_driver_zip(&zip, &dest).expect("accepted");
        assert_eq!(got.entry_library_name, "vulkan.ad08xx.so");
        assert_eq!(got.library_sha256, sha256_hex(&elf));
        assert_eq!(fs::read(&got.entry_library_path).expect("read"), elf);
        assert_eq!(got.meta_name.as_deref(), Some("Synthetic"));
        let _ = fs::remove_dir_all(dest.parent().expect("parent"));
    }

    #[test]
    fn zip_slip_and_path_traversal_are_refused() {
        let elf = turnip_like_elf();
        for (tag, name) in [
            ("dotdot", "../vulkan.ad08xx.so"),
            ("nested-dotdot", "lib/../../vulkan.ad08xx.so"),
            ("absolute", "/data/local/tmp/vulkan.ad08xx.so"),
            ("backslash", "..\\vulkan.ad08xx.so"),
            ("dot", "./vulkan.ad08xx.so"),
        ] {
            let zip = stored_zip(&[(name, &elf, 0)]);
            assert_refused(
                tag,
                &zip,
                DriverError::ZipUnsafe,
                "leaves the driver directory",
            );
        }
        let symlink = stored_zip(&[("vulkan.ad08xx.so", &elf, u32::from(0o120_777u16) << 16)]);
        assert_refused("symlink", &symlink, DriverError::ZipUnsafe, "symbolic link");
    }

    #[test]
    fn a_second_elf_is_refused_whatever_its_name() {
        let elf = turnip_like_elf();
        for (tag, second) in [
            ("second-so", "libextra.so"),
            ("disguised", "readme.txt"),
            ("nested", "lib/arm64/vulkan.other.so"),
        ] {
            let zip = stored_zip(&[("vulkan.ad08xx.so", &elf, 0), (second, &elf, 0)]);
            assert_refused(
                tag,
                &zip,
                DriverError::ElfInvalid,
                "more than one shared library",
            );
        }
    }

    #[test]
    fn a_library_without_a_defined_hmi_is_refused() {
        let undefined = hal_elf(&["libc.so"], false);
        let zip = stored_zip(&[("vulkan.ad08xx.so", &undefined, 0)]);
        assert_refused("no-hmi", &zip, DriverError::ElfInvalid, "HMI");
    }

    #[test]
    fn a_library_without_section_headers_is_refused() {
        let mut elf = turnip_like_elf();
        elf[0x28..0x30].copy_from_slice(&0u64.to_le_bytes());
        elf[0x3C..0x3E].copy_from_slice(&0u16.to_le_bytes());
        let zip = stored_zip(&[("vulkan.ad08xx.so", &elf, 0)]);
        assert_refused(
            "no-shdr",
            &zip,
            DriverError::ElfInvalid,
            "no section headers",
        );
    }

    #[test]
    fn a_section_table_outside_the_file_is_refused() {
        let mut elf = turnip_like_elf();
        elf[0x28..0x30].copy_from_slice(&u64::MAX.to_le_bytes());
        let zip = stored_zip(&[("vulkan.ad08xx.so", &elf, 0)]);
        assert_refused("bad-shoff", &zip, DriverError::ElfInvalid, "malformed");
    }

    #[test]
    fn unlisted_and_vulkan_dependencies_are_refused() {
        let vulkan = hal_elf(&["libc.so", "libvulkan.so"], true);
        let zip = stored_zip(&[("vulkan.ad08xx.so", &vulkan, 0)]);
        assert_refused(
            "needs-vulkan",
            &zip,
            DriverError::ElfInvalid,
            "needs libvulkan.so",
        );

        let unlisted = hal_elf(&["libc.so", "libbinder.so"], true);
        let zip = stored_zip(&[("vulkan.ad08xx.so", &unlisted, 0)]);
        assert_refused(
            "unlisted",
            &zip,
            DriverError::ElfInvalid,
            "needs libbinder.so",
        );
    }

    #[test]
    fn meta_json_library_name_must_be_the_entry_library() {
        let elf = turnip_like_elf();
        let other = br#"{"libraryName":"libvulkan_freedreno.so"}"#;
        let zip = stored_zip(&[("meta.json", other, 0), ("vulkan.ad08xx.so", &elf, 0)]);
        assert_refused(
            "meta-differs",
            &zip,
            DriverError::ElfInvalid,
            "is not the entry library",
        );

        let traversal = br#"{"libraryName":"../vulkan.ad08xx.so"}"#;
        let zip = stored_zip(&[("meta.json", traversal, 0), ("vulkan.ad08xx.so", &elf, 0)]);
        assert_refused(
            "meta-traversal",
            &zip,
            DriverError::ElfInvalid,
            "plain shared-library",
        );

        let missing = br#"{"name":"No library"}"#;
        let zip = stored_zip(&[("meta.json", missing, 0), ("vulkan.ad08xx.so", &elf, 0)]);
        assert_refused(
            "meta-missing",
            &zip,
            DriverError::ElfInvalid,
            "no libraryName",
        );
    }

    #[test]
    fn meta_display_fields_are_clipped_to_128_bytes() {
        let elf = turnip_like_elf();
        let long = "\u{e9}".repeat(100); // 200 bytes of two-byte characters
        let meta = format!(r#"{{"name":"{long}","libraryName":"vulkan.ad08xx.so"}}"#);
        let zip = stored_zip(&[
            ("meta.json", meta.as_bytes(), 0),
            ("vulkan.ad08xx.so", &elf, 0),
        ]);
        let dest = scratch("clip");
        let got = extract_driver_zip(&zip, &dest).expect("accepted");
        let name = got.meta_name.expect("name");
        assert_eq!(name.len(), 128);
        assert!(name.chars().all(|c| c == '\u{e9}'));
        let _ = fs::remove_dir_all(dest.parent().expect("parent"));
    }

    #[test]
    fn a_dynamic_table_the_headers_disagree_on_is_refused() {
        let base = turnip_like_elf();
        let dyn_off = phdr_u64(&base, DYNAMIC_PHDR, 8);

        // The loader would read a table 16 bytes later than the sections describe.
        let mut moved = base.clone();
        for field in [8, 16] {
            set_phdr_u64(&mut moved, DYNAMIC_PHDR, field, dyn_off + 16);
        }
        set_phdr_u64(
            &mut moved,
            DYNAMIC_PHDR,
            32,
            phdr_u64(&base, DYNAMIC_PHDR, 32) - 16,
        );
        // The address maps to a different file offset than p_offset claims.
        let mut aliased = base.clone();
        set_phdr_u64(&mut aliased, DYNAMIC_PHDR, 16, dyn_off + 16);
        // The dynamic segment lies past the file-backed part of every PT_LOAD.
        let mut unmapped = base.clone();
        set_phdr_u64(&mut unmapped, DYNAMIC_PHDR, 16, 1 << 40);
        // The .dynamic section points somewhere else.
        let mut section = base.clone();
        let shoff = usize::try_from(u64::from_le_bytes(
            section[0x28..0x30].try_into().expect("8 bytes"),
        ))
        .expect("offset");
        let at = shoff + 64 * DYNAMIC_SHDR + 24;
        section[at..at + 8].copy_from_slice(&(dyn_off + 16).to_le_bytes());

        for (tag, elf) in [
            ("moved", moved),
            ("aliased", aliased),
            ("unmapped", unmapped),
            ("section", section),
        ] {
            let zip = stored_zip(&[("vulkan.ad08xx.so", &elf, 0)]);
            assert_refused(tag, &zip, DriverError::ElfInvalid, "disagree");
        }

        let mut none = base.clone();
        none[64 + 56 * DYNAMIC_PHDR..64 + 56 * DYNAMIC_PHDR + 4]
            .copy_from_slice(&0u32.to_le_bytes());
        let zip = stored_zip(&[("vulkan.ad08xx.so", &none, 0)]);
        assert_refused(
            "no-pt-dynamic",
            &zip,
            DriverError::ElfInvalid,
            "exactly one dynamic segment",
        );
    }

    #[test]
    fn text_relocations_and_writable_executable_segments_are_refused() {
        for (tag, extra) in [("dt-textrel", (22, 0)), ("df-textrel", (30, 0x4 | 0x8))] {
            let elf = hal_elf_with(&["libc.so"], true, &[extra]);
            let zip = stored_zip(&[("vulkan.ad08xx.so", &elf, 0)]);
            assert_refused(tag, &zip, DriverError::ElfInvalid, "text relocations");
        }
        let bind_now = hal_elf_with(&["libc.so"], true, &[(30, 0x2 | 0x8)]);
        assert!(check_hal_module("x.so", &bind_now).is_ok());

        let mut rwx = turnip_like_elf();
        rwx[64 + 4..64 + 8].copy_from_slice(&7u32.to_le_bytes()); // PF_R | PF_W | PF_X
        assert!(!is_valid_aarch64_elf(&rwx));
        let zip = stored_zip(&[("vulkan.ad08xx.so", &rwx, 0)]);
        assert_refused(
            "rwx",
            &zip,
            DriverError::ElfInvalid,
            "writable-and-executable",
        );
    }

    #[test]
    fn the_trimmed_allowlist_refuses_libutils_and_libcxx() {
        for dep in ["libutils.so", "libc++.so"] {
            let elf = hal_elf(&["libc.so", dep], true);
            assert!(
                check_hal_module("x.so", &elf).is_err_and(|why| why.contains(dep)),
                "{dep}"
            );
        }
    }

    #[test]
    fn exactly_one_non_executable_gnu_stack_is_required() {
        let stack = 64 + 56; // program header 1 is PT_GNU_STACK
        let mut missing = turnip_like_elf();
        missing[stack..stack + 4].copy_from_slice(&0u32.to_le_bytes()); // PT_NULL
        let mut twice = turnip_like_elf();
        let dynamic = 64 + 56 * DYNAMIC_PHDR;
        twice[dynamic..dynamic + 4].copy_from_slice(&0x6474_e551u32.to_le_bytes());
        let mut executable = turnip_like_elf();
        executable[stack + 4..stack + 8].copy_from_slice(&7u32.to_le_bytes());
        for (tag, elf) in [
            ("no-stack", missing),
            ("two-stacks", twice),
            ("x-stack", executable),
        ] {
            assert!(!is_valid_aarch64_elf(&elf), "{tag}");
            let zip = stored_zip(&[("vulkan.ad08xx.so", &elf, 0)]);
            assert_refused(tag, &zip, DriverError::ElfInvalid, "PT_GNU_STACK");
        }
        assert!(is_valid_aarch64_elf(&turnip_like_elf()));
    }

    #[test]
    fn any_library_like_second_entry_is_refused() {
        let elf = turnip_like_elf();
        // The last aligned word of the scanned window.
        let mut late_magic = vec![0u8; ELF_SCAN_BYTES];
        late_magic[ELF_SCAN_BYTES - 4..].copy_from_slice(&ELF_MAGIC);
        let exec = u32::from(0o100_755u16) << 16;
        for (tag, name, data, attr) in [
            ("so-name", "lib/Extra.SO", &b"not an elf"[..], 0),
            ("exec-bit", "run.sh", &b"#!/bin/sh"[..], exec),
            ("aligned-magic", "blob.bin", &late_magic[..], 0),
        ] {
            let zip = stored_zip(&[("vulkan.ad08xx.so", &elf, 0), (name, data, attr)]);
            assert_refused(
                tag,
                &zip,
                DriverError::ElfInvalid,
                "more than one shared library",
            );
        }

        // Unaligned or past the first 64 KiB, the magic is just data.
        let mut unaligned = vec![0u8; 64];
        unaligned[3..7].copy_from_slice(&ELF_MAGIC);
        let mut far = vec![0u8; ELF_SCAN_BYTES + 64];
        far[ELF_SCAN_BYTES..ELF_SCAN_BYTES + 4].copy_from_slice(&ELF_MAGIC);
        for (tag, data) in [("unaligned", unaligned), ("far", far)] {
            let zip = stored_zip(&[("vulkan.ad08xx.so", &elf, 0), ("data.bin", &data, 0)]);
            let dest = scratch(tag);
            extract_driver_zip(&zip, &dest).expect(tag);
            let _ = fs::remove_dir_all(dest.parent().expect("parent"));
        }
    }

    #[test]
    fn names_equal_ignoring_case_or_a_trailing_slash_are_refused() {
        let elf = turnip_like_elf();
        for (tag, a, b) in [
            ("case", "meta.json", "META.JSON"),
            ("dir-and-file", "lib/", "lib"),
            ("dir-twice", "lib/", "LIB/"),
        ] {
            let zip = stored_zip(&[(a, b"{}", 0), (b, b"{}", 0), ("vulkan.ad08xx.so", &elf, 0)]);
            assert_refused(tag, &zip, DriverError::ZipUnsafe, "differ only in case");
        }
    }

    /// `zip` with `comment` as its archive comment.
    fn with_comment(mut zip: Vec<u8>, comment: &[u8]) -> Vec<u8> {
        let eocd = zip.len() - 22;
        let len = u16::try_from(comment.len()).expect("short comment");
        zip[eocd + 20..eocd + 22].copy_from_slice(&len.to_le_bytes());
        zip.extend_from_slice(comment);
        zip
    }

    #[test]
    fn a_fake_eocd_in_the_comment_never_wins() {
        let elf = turnip_like_elf();
        let zip = stored_zip(&[("vulkan.ad08xx.so", &elf, 0)]);
        let real = zip[zip.len() - 22..].to_vec();

        // A copy of the real record as the last 22 bytes is a second valid EOCD.
        let ambiguous = with_comment(zip.clone(), &real);
        assert_refused(
            "two-eocd",
            &ambiguous,
            DriverError::ZipUnsafe,
            "more than one end-of-central-directory",
        );

        // A fake whose comment length does not reach the end of the file is ignored.
        let mut fake = real.clone();
        fake[20..22].copy_from_slice(&9u16.to_le_bytes());
        let mut comment = fake;
        comment.extend_from_slice(b"tail");
        let ignored = with_comment(zip.clone(), &comment);
        let dest = scratch("fake-eocd");
        extract_driver_zip(&ignored, &dest).expect("the real EOCD is used");
        let _ = fs::remove_dir_all(dest.parent().expect("parent"));

        // A central directory overlapping its EOCD is refused.
        let mut overlapping = zip.clone();
        let eocd = overlapping.len() - 22;
        let size = u32::from_le_bytes(overlapping[eocd + 12..eocd + 16].try_into().expect("4"));
        overlapping[eocd + 12..eocd + 16].copy_from_slice(&(size + 4).to_le_bytes());
        assert_eq!(
            extract_driver_zip(&overlapping, &scratch("overlap")).unwrap_err(),
            DriverError::ZipUnsafe
        );
    }

    #[test]
    fn central_directory_bytes_must_all_belong_to_entries() {
        let elf = turnip_like_elf();
        let zip = stored_zip(&[("vulkan.ad08xx.so", &elf, 0)]);
        let eocd = zip.len() - 22;
        let mut padded = zip[..eocd].to_vec();
        padded.extend_from_slice(&[0u8; 4]);
        let mut record = zip[eocd..].to_vec();
        let size = u32::from_le_bytes(record[12..16].try_into().expect("4"));
        record[12..16].copy_from_slice(&(size + 4).to_le_bytes());
        padded.extend_from_slice(&record);
        assert_refused(
            "cd-slack",
            &padded,
            DriverError::ZipUnsafe,
            "do not account for",
        );
    }

    #[test]
    fn hmi_is_resolved_through_dt_symtab() {
        // A later DT_SYMTAB wins, as in the loader.
        let moved = hal_elf_with(&["libc.so"], true, &[(6, 0)]);
        let zip = stored_zip(&[("vulkan.ad08xx.so", &moved, 0)]);
        assert_refused("symtab", &zip, DriverError::ElfInvalid, "disagree");

        let bad_entsize = hal_elf_with(&["libc.so"], true, &[(11, 16)]);
        let zip = stored_zip(&[("vulkan.ad08xx.so", &bad_entsize, 0)]);
        assert_refused("syment", &zip, DriverError::ElfInvalid, "malformed");
    }

    #[test]
    fn hostile_elf_bytes_never_panic() {
        let base = turnip_like_elf();
        let check = |elf: &[u8]| {
            let _ = is_valid_aarch64_elf(elf);
            let _ = read_hal_module_symbols(elf);
            let _ = check_hal_module("x.so", elf);
        };
        for len in 0..=base.len() {
            check(&base[..len]);
        }
        for at in 0..base.len() {
            for value in [0x00, 0x01, 0x7f, 0x80, 0xff] {
                let mut elf = base.clone();
                elf[at] = value;
                check(&elf);
            }
        }
        // Deterministic multi-byte corruption (xorshift64).
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..4000 {
            let mut elf = base.clone();
            for _ in 0..4 {
                let at = usize::try_from(next() % base.len() as u64).expect("index");
                elf[at] = next().to_le_bytes()[0];
            }
            check(&elf);
        }
    }

    #[test]
    fn meta_json_with_duplicate_keys_or_bad_text_is_refused() {
        let elf = turnip_like_elf();
        for (tag, meta, needle) in [
            (
                "dup",
                &br#"{"libraryName":"vulkan.ad08xx.so","libraryName":"other.so"}"#[..],
                "repeats a key",
            ),
            (
                "not-json",
                &b"libraryName=vulkan.ad08xx.so"[..],
                "not a JSON",
            ),
            ("not-utf8", &b"{\"name\":\"\xff\"}"[..], "not UTF-8"),
        ] {
            let zip = stored_zip(&[("meta.json", meta, 0), ("vulkan.ad08xx.so", &elf, 0)]);
            assert_refused(tag, &zip, DriverError::ElfInvalid, needle);
        }
    }

    #[test]
    fn meta_display_fields_lose_invisible_characters() {
        let elf = turnip_like_elf();
        let meta = br#"{"name":"Tur\u202enip\u200b","driverVersion":"\u0007\u2066","libraryName":"vulkan.ad08xx.so"}"#;
        let zip = stored_zip(&[("meta.json", meta, 0), ("vulkan.ad08xx.so", &elf, 0)]);
        let dest = scratch("invisible");
        let got = extract_driver_zip(&zip, &dest).expect("accepted");
        assert_eq!(got.meta_name.as_deref(), Some("Turnip"));
        assert_eq!(got.meta_driver_version, None);
        let _ = fs::remove_dir_all(dest.parent().expect("parent"));
    }

    #[test]
    fn hal_symbols_are_read_through_the_section_headers() {
        let symbols = read_hal_module_symbols(&turnip_like_elf()).expect("symbols");
        assert!(symbols.defines_hmi);
        assert_eq!(
            symbols.needed.first().map(String::as_str),
            Some("libcutils.so")
        );
        assert_eq!(symbols.needed.len(), 9);
        assert!(check_hal_module("x.so", &turnip_like_elf()).is_ok());
    }
}
