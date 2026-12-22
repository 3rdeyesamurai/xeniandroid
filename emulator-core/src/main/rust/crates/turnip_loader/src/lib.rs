#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

pub mod inflate;
pub mod sha256;
pub mod zip_safe;

use core::ffi::{c_char, c_int, c_void};
use core::fmt::Write as _;
use core::sync::atomic::{AtomicBool, Ordering};
use std::collections::BTreeMap;
use std::ffi::CString;
use std::fs::{self, File};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, RwLock};

pub use sha256::{sha256_bytes, sha256_hex};
pub use zip_safe::{
    crc32_ieee, extract_driver_zip, is_safe_so_basename, is_safe_zip_member_path,
    is_valid_aarch64_elf,
};

/// Security limits from `docs/architecture/contracts/driver-manifest.schema.json`.
pub const MAX_UNCOMPRESSED_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_ENTRY_COUNT: usize = 32;

/// FFI status codes aligned with `xenia_android_ffi.h`.
pub const STATUS_OK: i32 = 0;
pub const STATUS_INVALID_ARG: i32 = -1;
pub const STATUS_IO_ERROR: i32 = -5;
pub const STATUS_DRIVER_SHA_MISMATCH: i32 = -8;
pub const STATUS_DRIVER_ZIP_UNSAFE: i32 = -9;
pub const STATUS_DRIVER_ELF_INVALID: i32 = -10;
pub const STATUS_DRIVER_LOAD_FAILED: i32 = -11;

const REGISTRY_FILENAME: &str = ".driver-registry.json";

/// Process-wide atomic flag for `TU_DEBUG=sysmem` fallback (`FR-DRV-4`, `CR-m7`).
/// Avoids POSIX-undefined multithreaded `setenv`/`unsetenv` mutations of `environ`.
static TU_DEBUG_SYSMEM_ENABLED: AtomicBool = AtomicBool::new(false);

/// Verification status of a Turnip A8xx Vulkan driver package (`FR-DRV-2`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriverVerifyStatus {
    Verified = 0,
    Unverified = 1,
    Mismatch = 2,
}

impl DriverVerifyStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::Unverified => "unverified",
            Self::Mismatch => "mismatch",
        }
    }

    fn from_str(s: &str) -> Option<Self> {
        match s {
            "verified" => Some(Self::Verified),
            "unverified" => Some(Self::Unverified),
            "mismatch" => Some(Self::Mismatch),
            _ => None,
        }
    }
}

/// Errors returned by `DriverManager` operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriverError {
    InvalidArg,
    IoError,
    ShaMismatch,
    ZipUnsafe,
    ElfInvalid,
    LoadFailed,
}

impl DriverError {
    #[must_use]
    pub const fn to_status_code(self) -> i32 {
        match self {
            Self::InvalidArg => STATUS_INVALID_ARG,
            Self::IoError => STATUS_IO_ERROR,
            Self::ShaMismatch => STATUS_DRIVER_SHA_MISMATCH,
            Self::ZipUnsafe => STATUS_DRIVER_ZIP_UNSAFE,
            Self::ElfInvalid => STATUS_DRIVER_ELF_INVALID,
            Self::LoadFailed => STATUS_DRIVER_LOAD_FAILED,
        }
    }
}

/// Registered Turnip driver descriptor (`gpu-thermal-and-telemetry.md §1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverInfo {
    pub driver_id: String,
    pub display_name: String,
    pub sha256_hex: String,
    pub mesa_commit: String,
    pub entry_library_name: String,
    pub entry_library_path: PathBuf,
    /// Root extraction directory for this driver (`AS-6`: ensures clean removal in `delete`).
    pub driver_dir: PathBuf,
    pub status: DriverVerifyStatus,
    pub is_bundled: bool,
}

/// Manages installed Turnip Vulkan drivers, active selection, rollback, and on-disk persistence (`QA M-3`).
#[derive(Debug, Default)]
pub struct DriverManager {
    drivers: BTreeMap<String, DriverInfo>,
    active_driver_id: Option<String>,
    last_known_good_id: Option<String>,
    tu_debug_sysmem: bool,
    registry_root: Option<PathBuf>,
}

impl DriverManager {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            drivers: BTreeMap::new(),
            active_driver_id: None,
            last_known_good_id: None,
            tu_debug_sysmem: false,
            registry_root: None,
        }
    }

    /// Loads persisted driver registry state from `extract_root/.driver-registry.json` (`QA M-3`).
    /// Drops any stale entries whose `.so` file no longer exists on disk.
    #[must_use]
    pub fn load_from_root(extract_root: &Path) -> Self {
        let mut mgr = Self::new();
        mgr.ensure_loaded_from_root(extract_root);
        mgr
    }

    /// Binds `extract_root` and loads any previously persisted registry state if not already loaded.
    pub fn ensure_loaded_from_root(&mut self, extract_root: &Path) {
        if self.registry_root.as_deref() == Some(extract_root) {
            return;
        }
        self.registry_root = Some(extract_root.to_path_buf());
        let reg_path = extract_root.join(REGISTRY_FILENAME);
        let Ok(text) = fs::read_to_string(&reg_path) else {
            return;
        };
        let (loaded_drivers, loaded_active, loaded_lkg) = parse_registry_text(&text, extract_root);
        for (id, info) in loaded_drivers {
            self.drivers.entry(id).or_insert(info);
        }
        if self.active_driver_id.is_none() {
            if let Some(a) = loaded_active {
                if self.drivers.contains_key(&a) {
                    self.active_driver_id = Some(a);
                }
            }
        }
        if self.last_known_good_id.is_none() {
            if let Some(lkg) = loaded_lkg {
                if self.drivers.contains_key(&lkg) {
                    self.last_known_good_id = Some(lkg);
                }
            }
        }
    }

    fn persist_registry(&self) {
        let Some(root) = self.registry_root.as_deref() else {
            return;
        };
        if fs::create_dir_all(root).is_err() {
            return;
        }
        let content = serialize_registry_text(
            &self.drivers,
            self.active_driver_id.as_deref(),
            self.last_known_good_id.as_deref(),
        );
        let tmp_path = root.join(format!("{REGISTRY_FILENAME}.tmp.{}", std::process::id()));
        let final_path = root.join(REGISTRY_FILENAME);
        let Ok(mut f) = File::create(&tmp_path) else {
            return;
        };
        if f.write_all(content.as_bytes()).is_ok() && f.sync_all().is_ok() {
            let _ = fs::rename(&tmp_path, &final_path);
        } else {
            let _ = fs::remove_file(&tmp_path);
        }
    }

    /// Imports and verifies a Turnip ZIP package from raw bytes into `extract_root/<driver_id>/`.
    ///
    /// - If `expected_sha256` is `Some(hex)` (non-empty): MUST be a valid 64-hex SHA-256 matching
    ///   the archive (`AS-4`: no sentinel bypass).
    /// - If `expected_sha256` is `None` (or empty): user-imported ZIP -> `DriverVerifyStatus::Unverified`.
    #[allow(clippy::missing_errors_doc, clippy::too_many_arguments)]
    pub fn import_zip_bytes(
        &mut self,
        zip_bytes: &[u8],
        expected_sha256: Option<&str>,
        extract_root: &Path,
        driver_id_hint: Option<&str>,
        display_name_hint: Option<&str>,
        mesa_commit: &str,
        is_bundled: bool,
    ) -> Result<DriverInfo, DriverError> {
        self.ensure_loaded_from_root(extract_root);

        let actual_sha = sha256_hex(zip_bytes);
        let status = match expected_sha256.filter(|s| !s.is_empty()) {
            Some(expected) => {
                if is_valid_sha256_hex(expected) && expected.eq_ignore_ascii_case(&actual_sha) {
                    DriverVerifyStatus::Verified
                } else {
                    return Err(DriverError::ShaMismatch);
                }
            }
            None => DriverVerifyStatus::Unverified,
        };

        let driver_id = match driver_id_hint.filter(|s| !s.is_empty()) {
            Some(id) if is_safe_driver_id(id) => id.to_owned(),
            Some(_) => return Err(DriverError::InvalidArg),
            None => format!("user-turnip-{}", &actual_sha[..12]),
        };

        let dest_dir = extract_root.join(&driver_id);
        if dest_dir.parent() != Some(extract_root) {
            return Err(DriverError::InvalidArg);
        }

        let extracted = extract_driver_zip(zip_bytes, &dest_dir)?;

        let display_name = display_name_hint
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| {
                extracted.meta_name.clone().map(|n| {
                    if let Some(ref ver) = extracted.meta_driver_version {
                        format!("{n} ({ver})")
                    } else {
                        n
                    }
                })
            })
            .unwrap_or_else(|| driver_id.clone());

        let info = DriverInfo {
            driver_id: driver_id.clone(),
            display_name,
            sha256_hex: actual_sha,
            mesa_commit: mesa_commit.to_owned(),
            entry_library_name: extracted.entry_library_name,
            entry_library_path: extracted.entry_library_path,
            driver_dir: dest_dir,
            status,
            is_bundled,
        };

        self.drivers.insert(driver_id.clone(), info.clone());
        if self.active_driver_id.is_none() {
            self.active_driver_id = Some(driver_id.clone());
        }
        if is_bundled && self.last_known_good_id.is_none() {
            self.last_known_good_id = Some(driver_id);
        }
        self.persist_registry();
        Ok(info)
    }

    #[must_use]
    pub fn list(&self) -> Vec<DriverInfo> {
        self.drivers.values().cloned().collect()
    }

    #[must_use]
    pub fn active_driver_id(&self) -> Option<&str> {
        self.active_driver_id.as_deref()
    }

    #[must_use]
    pub fn last_known_good_id(&self) -> Option<&str> {
        self.last_known_good_id.as_deref()
    }

    #[must_use]
    pub const fn tu_debug_sysmem(&self) -> bool {
        self.tu_debug_sysmem
    }

    /// Selects an installed driver as active (refuses `Mismatch` status).
    #[allow(clippy::missing_errors_doc)]
    pub fn select_active(&mut self, driver_id: &str) -> Result<(), DriverError> {
        let Some(info) = self.drivers.get(driver_id) else {
            return Err(DriverError::InvalidArg);
        };
        if info.status == DriverVerifyStatus::Mismatch {
            return Err(DriverError::ShaMismatch);
        }
        self.active_driver_id = Some(driver_id.to_owned());
        self.persist_registry();
        Ok(())
    }

    /// Deletes a user-imported driver (refuses deleting a bundled driver).
    #[allow(clippy::missing_errors_doc)]
    pub fn delete(&mut self, driver_id: &str) -> Result<(), DriverError> {
        if !is_safe_driver_id(driver_id) {
            return Err(DriverError::InvalidArg);
        }
        let Some(info) = self.drivers.get(driver_id) else {
            return Err(DriverError::InvalidArg);
        };
        if info.is_bundled {
            return Err(DriverError::InvalidArg);
        }
        let dir = info.driver_dir.clone();
        // Defense-in-depth: never remove a directory outside registry_root.
        let safe_to_remove = self
            .registry_root
            .as_deref()
            .is_none_or(|root| dir.parent() == Some(root));
        self.drivers.remove(driver_id);
        if safe_to_remove {
            let _ = fs::remove_dir_all(dir);
        }
        if self.active_driver_id.as_deref() == Some(driver_id) {
            self.active_driver_id = self.last_known_good_id.clone();
        }
        self.persist_registry();
        Ok(())
    }

    /// Resolves the driver to open, records `TU_DEBUG=sysmem` toggle atomically, and invokes `loader`.
    /// On failure, rolls back `active_driver_id` to `last_known_good_id`.
    #[allow(clippy::missing_errors_doc)]
    pub fn open_with_loader<F>(
        &mut self,
        driver_id: &str,
        enable_sysmem_fallback: bool,
        loader: F,
    ) -> Result<*mut c_void, DriverError>
    where
        F: FnOnce(&Path) -> Result<*mut c_void, DriverError>,
    {
        let target_id = if driver_id.is_empty() {
            self.active_driver_id
                .clone()
                .ok_or(DriverError::InvalidArg)?
        } else {
            driver_id.to_owned()
        };

        let info = self
            .drivers
            .get(&target_id)
            .ok_or(DriverError::InvalidArg)?
            .clone();
        if info.status == DriverVerifyStatus::Mismatch {
            return Err(DriverError::ShaMismatch);
        }

        self.tu_debug_sysmem = enable_sysmem_fallback;
        apply_tu_debug_env(enable_sysmem_fallback);

        match loader(&info.entry_library_path) {
            Ok(handle) => {
                self.active_driver_id = Some(target_id.clone());
                if info.status == DriverVerifyStatus::Verified {
                    self.last_known_good_id = Some(target_id);
                }
                self.persist_registry();
                Ok(handle)
            }
            Err(err) => {
                if let Some(lkg) = self.last_known_good_id.clone() {
                    self.active_driver_id = Some(lkg);
                    self.persist_registry();
                }
                Err(err)
            }
        }
    }

    /// Serializes installed drivers to a JSON array for `xe_driver_list`.
    #[must_use]
    pub fn list_to_json(&self) -> String {
        let mut out = String::from("[");
        for (i, d) in self.drivers.values().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let active = self.active_driver_id.as_deref() == Some(d.driver_id.as_str());
            let _ = write!(
                out,
                "{{\"driver_id\":\"{}\",\"display_name\":\"{}\",\"sha256\":\"{}\",\"mesa_commit\":\"{}\",\"library\":\"{}\",\"status\":\"{}\",\"bundled\":{},\"active\":{}}}",
                escape_json(&d.driver_id),
                escape_json(&d.display_name),
                escape_json(&d.sha256_hex),
                escape_json(&d.mesa_commit),
                escape_json(&d.entry_library_name),
                d.status.as_str(),
                d.is_bundled,
                active,
            );
        }
        out.push(']');
        out
    }
}

/// Validates a driver identifier against path traversal (`CR-M3`).
/// Rejects `"."`, `".."`, leading/trailing dots, consecutive dots, and path separators.
#[must_use]
pub fn is_safe_driver_id(id: &str) -> bool {
    if id.is_empty()
        || id.len() > 64
        || id == "."
        || id == ".."
        || id.starts_with('.')
        || id.ends_with('.')
        || id.contains("..")
        || id.contains('/')
        || id.contains('\\')
    {
        return false;
    }
    let bytes = id.as_bytes();
    if !(bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit()) {
        return false;
    }
    bytes
        .iter()
        .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Escapes all JSON-unsafe characters including ASCII control chars `< 0x20` (`CR-m4`, `AS-6`).
#[must_use]
pub fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

fn serialize_registry_text(
    drivers: &BTreeMap<String, DriverInfo>,
    active: Option<&str>,
    lkg: Option<&str>,
) -> String {
    // Line-oriented tab-free key-value record format stored inside extract_root/.driver-registry.json
    // (encoded as a valid JSON object for inspectability, parsed deterministically with zero external crates).
    let mut out = String::from("{\n");
    let _ = writeln!(
        out,
        "  \"active_driver_id\": \"{}\",",
        escape_json(active.unwrap_or(""))
    );
    let _ = writeln!(
        out,
        "  \"last_known_good_id\": \"{}\",",
        escape_json(lkg.unwrap_or(""))
    );
    out.push_str("  \"drivers\": [\n");
    for (idx, d) in drivers.values().enumerate() {
        let comma = if idx + 1 < drivers.len() { "," } else { "" };
        let _ = writeln!(
            out,
            "    {{\"driver_id\":\"{}\",\"display_name\":\"{}\",\"sha256\":\"{}\",\"mesa_commit\":\"{}\",\"library\":\"{}\",\"status\":\"{}\",\"bundled\":{}}}{comma}",
            escape_json(&d.driver_id),
            escape_json(&d.display_name),
            escape_json(&d.sha256_hex),
            escape_json(&d.mesa_commit),
            escape_json(&d.entry_library_name),
            d.status.as_str(),
            d.is_bundled,
        );
    }
    out.push_str("  ]\n}\n");
    out
}

fn extract_json_str_field(line: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\":");
    let pos = line.find(&needle)?;
    let rest = line[pos + needle.len()..].trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    if let Ok(code) = u32::from_str_radix(&hex, 16) {
                        if let Some(c) = char::from_u32(code) {
                            out.push(c);
                        }
                    }
                }
                other => out.push(other),
            }
        } else if ch == '"' {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

fn extract_json_bool_field(line: &str, key: &str) -> Option<bool> {
    let needle = format!("\"{key}\":");
    let pos = line.find(&needle)?;
    let rest = line[pos + needle.len()..].trim_start();
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

fn parse_registry_text(
    text: &str,
    extract_root: &Path,
) -> (BTreeMap<String, DriverInfo>, Option<String>, Option<String>) {
    let mut drivers = BTreeMap::new();
    let mut active = None;
    let mut lkg = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("\"active_driver_id\"") {
            active = extract_json_str_field(trimmed, "active_driver_id").filter(|s| !s.is_empty());
        } else if trimmed.starts_with("\"last_known_good_id\"") {
            lkg = extract_json_str_field(trimmed, "last_known_good_id").filter(|s| !s.is_empty());
        } else if trimmed.starts_with("{\"driver_id\":") {
            let Some(driver_id) = extract_json_str_field(trimmed, "driver_id") else {
                continue;
            };
            if !is_safe_driver_id(&driver_id) {
                continue;
            }
            let Some(library) = extract_json_str_field(trimmed, "library") else {
                continue;
            };
            if !is_safe_so_basename(&library) {
                continue;
            }
            let driver_dir = extract_root.join(&driver_id);
            let entry_library_path = driver_dir.join(&library);
            if !entry_library_path.is_file() {
                continue;
            }
            let display_name = extract_json_str_field(trimmed, "display_name")
                .unwrap_or_else(|| driver_id.clone());
            let sha256_hex = extract_json_str_field(trimmed, "sha256").unwrap_or_default();
            let mesa_commit = extract_json_str_field(trimmed, "mesa_commit").unwrap_or_default();
            let status = extract_json_str_field(trimmed, "status")
                .and_then(|s| DriverVerifyStatus::from_str(&s))
                .unwrap_or(DriverVerifyStatus::Unverified);
            let is_bundled = extract_json_bool_field(trimmed, "bundled").unwrap_or(false);
            drivers.insert(
                driver_id.clone(),
                DriverInfo {
                    driver_id,
                    display_name,
                    sha256_hex,
                    mesa_commit,
                    entry_library_name: library,
                    entry_library_path,
                    driver_dir,
                    status,
                    is_bundled,
                },
            );
        }
    }
    (drivers, active, lkg)
}

/// Records the `TU_DEBUG=sysmem` fallback state atomically without calling multithreaded-UB
/// `setenv`/`unsetenv` (`FR-DRV-4`, `CR-m7`).
pub fn apply_tu_debug_env(enable_sysmem: bool) {
    TU_DEBUG_SYSMEM_ENABLED.store(enable_sysmem, Ordering::Release);
}

/// Returns whether the `TU_DEBUG=sysmem` fallback mode is currently enabled.
#[must_use]
pub fn is_tu_debug_sysmem_enabled() -> bool {
    TU_DEBUG_SYSMEM_ENABLED.load(Ordering::Acquire)
}

/// Opens a Turnip ICD shared object with Android 15/16 SELinux & Bionic `sphal` namespace
/// isolation on Android (`AS-1`, `ADR-0004`), or `dlopen(RTLD_LOCAL | RTLD_NOW)` on Unix host.
/// Never links or opens `libvulkan.so` (`GATE-C6`).
#[cfg(target_os = "android")]
#[allow(clippy::missing_errors_doc)]
pub fn dlopen_turnip_library_with_dir(
    so_path: &Path,
    native_lib_dir: Option<&Path>,
) -> Result<*mut c_void, DriverError> {
    use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};

    const RTLD_LOCAL: c_int = 0;
    const RTLD_NOW: c_int = 2;
    const RTLD_DEFAULT: *mut c_void = core::ptr::null_mut();
    const ANDROID_DLEXT_USE_LIBRARY_FD: u64 = 0x10;
    const ANDROID_DLEXT_USE_NAMESPACE: u64 = 0x200;
    const ANDROID_NAMESPACE_TYPE_ISOLATED: u64 = 1;
    const ANDROID_NAMESPACE_TYPE_SHARED: u64 = 2;
    const MFD_CLOEXEC: u32 = 0x0001;
    const MFD_ALLOW_SEALING: u32 = 0x0002;
    const F_ADD_SEALS: c_int = 1033;
    const F_SEAL_SEAL: c_int = 0x0001;
    const F_SEAL_SHRINK: c_int = 0x0002;
    const F_SEAL_GROW: c_int = 0x0004;
    const F_SEAL_WRITE: c_int = 0x0008;
    const SYS_MEMFD_CREATE_AARCH64: core::ffi::c_long = 279;

    #[repr(C)]
    struct AndroidDlextInfo {
        flags: u64,
        reserved_addr: *mut c_void,
        reserved_size: usize,
        relro_fd: c_int,
        library_fd: c_int,
        library_fd_offset: i64,
        library_namespace: *mut c_void,
    }

    type FnAndroidDlopenExt = unsafe extern "C" fn(
        filename: *const c_char,
        flags: c_int,
        extinfo: *const AndroidDlextInfo,
    ) -> *mut c_void;
    type FnGetExportedNamespace = unsafe extern "C" fn(name: *const c_char) -> *mut c_void;
    type FnCreateNamespace = unsafe extern "C" fn(
        name: *const c_char,
        ld_library_path: *const c_char,
        default_library_path: *const c_char,
        ns_type: u64,
        permitted_when_isolated_path: *const c_char,
        parent: *mut c_void,
    ) -> *mut c_void;

    extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
        fn dlerror() -> *const c_char;
        fn syscall(number: core::ffi::c_long, ...) -> core::ffi::c_long;
        fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
        fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
        fn lseek(fd: c_int, offset: i64, whence: c_int) -> i64;
    }

    // 1. Read validated .so bytes and stage into a sealed read-only anonymous memfd
    //    (avoids SELinux neverallow on executing app_data_file in filesDir).
    let soname = so_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("vulkan.ad08xx.so");
    // Every failure names its cause: the caller shows it to the user.
    let fail = |cause: &str, err: DriverError| {
        record_load_error(format!("driver library {soname} {cause}"));
        err
    };
    let so_bytes =
        fs::read(so_path).map_err(|_| fail("could not be read", DriverError::IoError))?;
    if !is_valid_aarch64_elf(&so_bytes) {
        return Err(fail(
            "is not an arm64 shared library",
            DriverError::ElfInvalid,
        ));
    }

    let memfd_name = c"xenia_turnip_icd";
    // SAFETY: memfd_create syscall with valid NUL-terminated name and flags.
    let raw_fd = unsafe {
        syscall(
            SYS_MEMFD_CREATE_AARCH64,
            memfd_name.as_ptr(),
            MFD_CLOEXEC | MFD_ALLOW_SEALING,
        )
    };
    if raw_fd < 0 {
        return Err(fail(
            "could not be staged in memory (memfd_create failed)",
            DriverError::LoadFailed,
        ));
    }
    #[allow(clippy::cast_possible_truncation)]
    let memfd_raw = raw_fd as c_int;
    // SAFETY: memfd_raw >= 0 is a freshly created memfd owned exclusively here.
    let memfd = unsafe { OwnedFd::from_raw_fd(memfd_raw) };

    let mut written = 0usize;
    while written < so_bytes.len() {
        // SAFETY: memfd is valid and slice pointer/length are in bounds.
        let n = unsafe {
            write(
                memfd.as_raw_fd(),
                so_bytes[written..].as_ptr().cast::<c_void>(),
                so_bytes.len() - written,
            )
        };
        if n <= 0 {
            return Err(fail("could not be staged in memory", DriverError::IoError));
        }
        #[allow(clippy::cast_sign_loss)]
        {
            written += n as usize;
        }
    }
    // SAFETY: Rewinding memfd offset to 0 before sealing and passing to android_dlopen_ext.
    if unsafe { lseek(memfd.as_raw_fd(), 0, 0) } != 0 {
        return Err(fail("could not be staged in memory", DriverError::IoError));
    }
    let seals = F_SEAL_WRITE | F_SEAL_SHRINK | F_SEAL_GROW | F_SEAL_SEAL;
    // SAFETY: memfd was created with MFD_ALLOW_SEALING; sealing prevents post-validation tampering.
    let _ = unsafe { fcntl(memfd.as_raw_fd(), F_ADD_SEALS, seals) };

    // 2. Resolve android_dlopen_ext and linker namespace helpers dynamically (no private link deps).
    // SAFETY: RTLD_DEFAULT lookup for Bionic public/exported linker symbols.
    let dlopen_ext_ptr = unsafe { dlsym(RTLD_DEFAULT, c"android_dlopen_ext".as_ptr()) };
    if dlopen_ext_ptr.is_null() {
        return Err(fail(
            "cannot be opened: android_dlopen_ext is unavailable",
            DriverError::LoadFailed,
        ));
    }
    // SAFETY: Symbol signature matches Bionic <android/dlext.h> android_dlopen_ext.
    let android_dlopen_ext: FnAndroidDlopenExt = unsafe { core::mem::transmute(dlopen_ext_ptr) };

    // 3. Build an isolated sphal-backed namespace so Turnip can resolve vendor DT_NEEDED
    //    (libcutils.so, libhardware.so, libsync.so) without touching app default namespace.
    let mut ns_ptr: *mut c_void = core::ptr::null_mut();
    // SAFETY: RTLD_DEFAULT lookup for Bionic namespace functions.
    let get_ns_ptr = unsafe { dlsym(RTLD_DEFAULT, c"android_get_exported_namespace".as_ptr()) };
    // SAFETY: RTLD_DEFAULT lookup for Bionic namespace functions.
    let create_ns_ptr = unsafe { dlsym(RTLD_DEFAULT, c"android_create_namespace".as_ptr()) };
    if !get_ns_ptr.is_null() && !create_ns_ptr.is_null() {
        // SAFETY: Matches Bionic android_get_exported_namespace signature.
        let get_ns: FnGetExportedNamespace = unsafe { core::mem::transmute(get_ns_ptr) };
        // SAFETY: Matches Bionic android_create_namespace signature.
        let create_ns: FnCreateNamespace = unsafe { core::mem::transmute(create_ns_ptr) };
        // SAFETY: "sphal" is the standard Android Same-Process HAL exported namespace.
        let sphal_ns = unsafe { get_ns(c"sphal".as_ptr()) };
        let mut search_paths = String::from("/vendor/lib64:/system/lib64");
        if let Some(dir) = so_path.parent().and_then(|p| p.to_str()) {
            search_paths.push(':');
            search_paths.push_str(dir);
        }
        if let Some(lib_dir) = native_lib_dir.and_then(|p| p.to_str()) {
            if !lib_dir.is_empty() {
                search_paths.push(':');
                search_paths.push_str(lib_dir);
            }
        }
        if let Ok(c_paths) = CString::new(search_paths) {
            // SAFETY: All CStrings are NUL-terminated; sphal_ns may be null (falls back to default parent).
            ns_ptr = unsafe {
                create_ns(
                    c"xenia_turnip_ns".as_ptr(),
                    c_paths.as_ptr(),
                    c_paths.as_ptr(),
                    ANDROID_NAMESPACE_TYPE_ISOLATED | ANDROID_NAMESPACE_TYPE_SHARED,
                    c_paths.as_ptr(),
                    sphal_ns,
                )
            };
        }
    }

    let c_soname = CString::new(soname).map_err(|_| DriverError::InvalidArg)?;
    let mut extinfo = AndroidDlextInfo {
        flags: ANDROID_DLEXT_USE_LIBRARY_FD
            | if ns_ptr.is_null() {
                0
            } else {
                ANDROID_DLEXT_USE_NAMESPACE
            },
        reserved_addr: core::ptr::null_mut(),
        reserved_size: 0,
        relro_fd: -1,
        library_fd: memfd.as_raw_fd(),
        library_fd_offset: 0,
        library_namespace: ns_ptr,
    };

    let dl_flags = RTLD_LOCAL | RTLD_NOW;
    // SAFETY: c_soname is NUL-terminated, extinfo holds a sealed memfd and optional sphal namespace.
    let mut handle = unsafe { android_dlopen_ext(c_soname.as_ptr(), dl_flags, &raw const extinfo) };
    if handle.is_null() {
        // The first attempt is the one built for a driver, so its reason is the one reported.
        // dlerror returns null or a string the linker owns until this thread's next dl* call.
        // SAFETY: the string is NUL-terminated and is copied before any other dl* call.
        let detail = unsafe {
            let message = dlerror();
            if message.is_null() {
                String::from("the linker gave no reason")
            } else {
                core::ffi::CStr::from_ptr(message)
                    .to_string_lossy()
                    .into_owned()
            }
        };
        if !ns_ptr.is_null() {
            // Retry with sealed memfd alone if namespace rejected the load.
            extinfo.flags = ANDROID_DLEXT_USE_LIBRARY_FD;
            extinfo.library_namespace = core::ptr::null_mut();
            // SAFETY: Retry with sealed memfd only.
            handle = unsafe {
                android_dlopen_ext(c_soname.as_ptr(), RTLD_LOCAL | RTLD_NOW, &raw const extinfo)
            };
        }
        if handle.is_null() {
            return Err(fail(
                &format!("could not be loaded: {detail}"),
                DriverError::LoadFailed,
            ));
        }
    }

    let sym = c"vkGetInstanceProcAddr";
    // SAFETY: handle is a valid non-null dlopen handle and sym is a valid NUL-terminated CStr.
    let proc_addr = unsafe { dlsym(handle, sym.as_ptr()) };
    if proc_addr.is_null() {
        // SAFETY: handle is valid and not yet closed.
        unsafe {
            let _ = dlclose(handle);
        }
        record_load_error(missing_loader_symbol_reason(soname));
        return Err(DriverError::LoadFailed);
    }
    Ok(handle)
}

/// Host Unix fallback for unit tests (`dlopen(RTLD_LOCAL | RTLD_NOW)`).
#[cfg(all(unix, not(target_os = "android")))]
#[allow(clippy::missing_errors_doc)]
pub fn dlopen_turnip_library_with_dir(
    so_path: &Path,
    _native_lib_dir: Option<&Path>,
) -> Result<*mut c_void, DriverError> {
    const RTLD_LOCAL: c_int = 0;
    const RTLD_NOW: c_int = 2;
    extern "C" {
        fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
    }
    let path_str = so_path.to_str().ok_or(DriverError::InvalidArg)?;
    let c_path = CString::new(path_str).map_err(|_| DriverError::InvalidArg)?;
    // SAFETY: c_path is a valid NUL-terminated CString; RTLD_LOCAL isolates Turnip symbols.
    let handle = unsafe { dlopen(c_path.as_ptr(), RTLD_LOCAL | RTLD_NOW) };
    if handle.is_null() {
        return Err(DriverError::LoadFailed);
    }
    let sym = c"vkGetInstanceProcAddr";
    // SAFETY: handle is a valid non-null dlopen handle and sym is a valid NUL-terminated CStr.
    let proc_addr = unsafe { dlsym(handle, sym.as_ptr()) };
    if proc_addr.is_null() {
        // SAFETY: handle is valid and not yet closed.
        unsafe {
            let _ = dlclose(handle);
        }
        record_load_error(missing_loader_symbol_reason(path_str));
        return Err(DriverError::LoadFailed);
    }
    Ok(handle)
}

#[cfg(not(unix))]
#[allow(clippy::missing_errors_doc)]
pub fn dlopen_turnip_library_with_dir(
    _so_path: &Path,
    _native_lib_dir: Option<&Path>,
) -> Result<*mut c_void, DriverError> {
    Err(DriverError::LoadFailed)
}

/// Reason recorded when a driver library cannot serve as a Vulkan loader.
fn missing_loader_symbol_reason(library: &str) -> String {
    format!(
        "driver library {library} exports no vkGetInstanceProcAddr (a Mesa HAL module exports only HMI), so it cannot be used as a Vulkan loader"
    )
}

static LAST_LOAD_ERROR: Mutex<String> = Mutex::new(String::new());

fn record_load_error(reason: String) {
    if let Ok(mut guard) = LAST_LOAD_ERROR.lock() {
        *guard = reason;
    }
}

/// Forgets the recorded failure reason; called at the start of each open attempt so a later
/// failure that records no reason never reports an older one.
pub fn clear_load_error() {
    record_load_error(String::new());
}

/// Human-readable reason of the most recent driver or loader open failure (empty when none).
#[must_use]
pub fn last_load_error() -> String {
    LAST_LOAD_ERROR
        .lock()
        .map_or_else(|_| String::new(), |g| g.clone())
}

/// Where the Vulkan handle injected into the emulator core comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoaderSource {
    /// The opened custom driver library, which exports `vkGetInstanceProcAddr`.
    CustomDriver,
    /// The Android system loader opened with `dlopen("libvulkan.so")`.
    SystemLoader,
}

/// Chooses the injected handle source. `custom_exports_loader_entry` is `None` when no custom
/// driver is open and `Some(exports vkGetInstanceProcAddr)` otherwise; a library without the
/// entry point cannot be a loader, so the system loader is used.
#[must_use]
pub const fn select_loader_source(custom_exports_loader_entry: Option<bool>) -> LoaderSource {
    match custom_exports_loader_entry {
        Some(true) => LoaderSource::CustomDriver,
        Some(false) | None => LoaderSource::SystemLoader,
    }
}

/// Opens the Android system Vulkan loader at run time (never linked, `GATE-C6`) and checks that
/// it exports `vkGetInstanceProcAddr`.
///
/// # Errors
/// `LoadFailed` when the library cannot be opened or lacks the entry point; the reason is
/// available from `last_load_error`.
#[cfg(unix)]
pub fn open_system_vulkan_loader() -> Result<*mut c_void, DriverError> {
    const RTLD_LOCAL: c_int = 0;
    const RTLD_NOW: c_int = 2;
    extern "C" {
        fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
    }
    clear_load_error();
    // SAFETY: the library name is a NUL-terminated literal.
    let handle = unsafe { dlopen(c"libvulkan.so".as_ptr(), RTLD_NOW | RTLD_LOCAL) };
    if handle.is_null() {
        record_load_error("the system Vulkan loader libvulkan.so could not be opened".to_owned());
        return Err(DriverError::LoadFailed);
    }
    // SAFETY: handle is a valid dlopen handle and the symbol name is NUL-terminated.
    if unsafe { dlsym(handle, c"vkGetInstanceProcAddr".as_ptr()) }.is_null() {
        // SAFETY: handle is valid and not yet closed.
        unsafe {
            let _ = dlclose(handle);
        }
        record_load_error(missing_loader_symbol_reason("libvulkan.so"));
        return Err(DriverError::LoadFailed);
    }
    Ok(handle)
}

/// Resolves `vkGetInstanceProcAddr` from an open loader handle (null when absent).
#[cfg(unix)]
#[must_use]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub fn instance_proc_addr(handle: *mut c_void) -> *mut c_void {
    extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }
    if handle.is_null() {
        return core::ptr::null_mut();
    }
    // SAFETY: handle is a non-null dlopen handle and the symbol name is NUL-terminated.
    unsafe { dlsym(handle, c"vkGetInstanceProcAddr".as_ptr()) }
}

#[cfg(not(unix))]
#[must_use]
pub fn instance_proc_addr(_handle: *mut c_void) -> *mut c_void {
    core::ptr::null_mut()
}

#[cfg(not(unix))]
#[allow(clippy::missing_errors_doc)]
pub fn open_system_vulkan_loader() -> Result<*mut c_void, DriverError> {
    Err(DriverError::LoadFailed)
}

/// Convenience wrapper without `native_lib_dir`.
#[allow(clippy::missing_errors_doc)]
pub fn dlopen_turnip_library(so_path: &Path) -> Result<*mut c_void, DriverError> {
    dlopen_turnip_library_with_dir(so_path, None)
}

static GLOBAL_DRIVER_MGR: OnceLock<RwLock<DriverManager>> = OnceLock::new();

/// Accesses the global `DriverManager` singleton.
pub fn global_driver_manager() -> &'static RwLock<DriverManager> {
    GLOBAL_DRIVER_MGR.get_or_init(|| RwLock::new(DriverManager::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loader_source_choice_without_dlopen() {
        assert_eq!(select_loader_source(None), LoaderSource::SystemLoader);
        assert_eq!(
            select_loader_source(Some(false)),
            LoaderSource::SystemLoader
        );
        assert_eq!(select_loader_source(Some(true)), LoaderSource::CustomDriver);
    }

    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    #[test]
    fn library_without_loader_entry_is_rejected_with_reason() {
        // libc exports neither vkGetInstanceProcAddr nor any Vulkan symbol.
        let rc = dlopen_turnip_library(Path::new("libc.so.6"));
        assert_eq!(rc, Err(DriverError::LoadFailed));
        let reason = last_load_error();
        assert!(reason.contains("vkGetInstanceProcAddr"), "{reason}");
        assert!(reason.contains("HMI"), "{reason}");
    }

    #[allow(clippy::cast_possible_truncation)]
    fn make_stored_zip(entries: &[(&str, &[u8], u32)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for &(name, data, ext_attr) in entries {
            let lfh_off = out.len() as u32;
            let name_b = name.as_bytes();
            let sz = data.len() as u32;
            let crc = crc32_ieee(data);
            // Local file header
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes()); // version needed
            out.extend_from_slice(&0u16.to_le_bytes()); // flags
            out.extend_from_slice(&0u16.to_le_bytes()); // stored
            out.extend_from_slice(&0u16.to_le_bytes()); // mtime
            out.extend_from_slice(&0u16.to_le_bytes()); // mdate
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&sz.to_le_bytes());
            out.extend_from_slice(&sz.to_le_bytes());
            out.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes()); // extra len
            out.extend_from_slice(name_b);
            out.extend_from_slice(data);

            // Central directory header
            cd.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            cd.extend_from_slice(&((3u16 << 8) | 0x0014u16).to_le_bytes()); // Unix
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&crc.to_le_bytes());
            cd.extend_from_slice(&sz.to_le_bytes());
            cd.extend_from_slice(&sz.to_le_bytes());
            cd.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&ext_attr.to_le_bytes());
            cd.extend_from_slice(&lfh_off.to_le_bytes());
            cd.extend_from_slice(name_b);
        }
        let cd_off = out.len() as u32;
        let cd_len = cd.len() as u32;
        out.extend_from_slice(&cd);
        // EOCD
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_len.to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    /// Builds a minimal valid 64-bit `AArch64` `ET_DYN` ELF with 16 KiB `PT_LOAD` and NX `PT_GNU_STACK`.
    fn fake_aarch64_elf() -> Vec<u8> {
        let mut elf = vec![0u8; 64 + 56 * 2];
        // Elf64_Ehdr
        elf[0..4].copy_from_slice(&[0x7f, b'E', b'L', b'F']);
        elf[4] = 2; // ELFCLASS64
        elf[5] = 1; // ELFDATA2LSB
        elf[6] = 1; // EV_CURRENT
        elf[16..18].copy_from_slice(&3u16.to_le_bytes()); // ET_DYN
        elf[18..20].copy_from_slice(&183u16.to_le_bytes()); // EM_AARCH64
        elf[20..24].copy_from_slice(&1u32.to_le_bytes()); // e_version = 1
        elf[32..40].copy_from_slice(&64u64.to_le_bytes()); // e_phoff = 64
        elf[52..54].copy_from_slice(&64u16.to_le_bytes()); // e_ehsize = 64
        elf[54..56].copy_from_slice(&56u16.to_le_bytes()); // e_phentsize = 56
        elf[56..58].copy_from_slice(&2u16.to_le_bytes()); // e_phnum = 2

        // PHDR 0: PT_LOAD aligned to 0x4000
        let p0 = 64;
        elf[p0..p0 + 4].copy_from_slice(&1u32.to_le_bytes()); // PT_LOAD
        elf[p0 + 4..p0 + 8].copy_from_slice(&5u32.to_le_bytes()); // PF_R | PF_X
        elf[p0 + 8..p0 + 16].copy_from_slice(&0u64.to_le_bytes()); // p_offset
        let elf_len = elf.len() as u64;
        elf[p0 + 32..p0 + 40].copy_from_slice(&elf_len.to_le_bytes()); // p_filesz
        elf[p0 + 48..p0 + 56].copy_from_slice(&0x4000u64.to_le_bytes()); // p_align = 16 KiB

        // PHDR 1: PT_GNU_STACK (RW, non-executable)
        let p1 = 64 + 56;
        elf[p1..p1 + 4].copy_from_slice(&0x6474_e551u32.to_le_bytes()); // PT_GNU_STACK
        elf[p1 + 4..p1 + 8].copy_from_slice(&6u32.to_le_bytes()); // PF_R | PF_W
        elf
    }

    #[test]
    fn sha256_nist_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn driver_id_traversal_rejected() {
        assert!(is_safe_driver_id("turnip-a8xx-v26.0.0-rc08"));
        assert!(!is_safe_driver_id("."));
        assert!(!is_safe_driver_id(".."));
        assert!(!is_safe_driver_id(".hidden"));
        assert!(!is_safe_driver_id("trailing."));
        assert!(!is_safe_driver_id("foo..bar"));
        assert!(!is_safe_driver_id("../evil"));
        assert!(!is_safe_driver_id("a/b"));
        assert!(!is_safe_driver_id("a\\b"));
        assert!(!is_safe_driver_id("-dash-start"));
    }

    #[test]
    fn zip_slip_symlink_duplicate_and_crc_rejected() {
        assert!(is_safe_zip_member_path("vulkan.ad08xx.so"));
        assert!(!is_safe_zip_member_path("../evil.so"));
        assert!(!is_safe_zip_member_path("/etc/passwd"));
        assert!(!is_safe_so_basename("evil\".so"));

        let tmp = std::env::temp_dir().join("xf7-turnip-test-unsafe");
        let _ = fs::remove_dir_all(&tmp);
        let elf = fake_aarch64_elf();

        // Zip-slip
        let bad_path_zip = make_stored_zip(&[("../evil.so", &elf, 0)]);
        assert_eq!(
            extract_driver_zip(&bad_path_zip, &tmp).unwrap_err(),
            DriverError::ZipUnsafe
        );

        // Symlink
        let symlink_attr = u32::from(0o120_777u16) << 16;
        let symlink_zip = make_stored_zip(&[("vulkan.ad08xx.so", &elf, symlink_attr)]);
        assert_eq!(
            extract_driver_zip(&symlink_zip, &tmp).unwrap_err(),
            DriverError::ZipUnsafe
        );

        // Duplicate ZIP member name (AS-2 TOCTOU prevention)
        let dup_zip = make_stored_zip(&[
            ("vulkan.ad08xx.so", &elf, 0),
            ("vulkan.ad08xx.so", b"corrupt-payload", 0),
        ]);
        assert_eq!(
            extract_driver_zip(&dup_zip, &tmp).unwrap_err(),
            DriverError::ZipUnsafe
        );
        // Must not leave files on disk when validation fails.
        assert!(!tmp.exists());

        // Corrupted CRC-32 (CR-m7)
        let mut bad_crc_zip = make_stored_zip(&[("vulkan.ad08xx.so", &elf, 0)]);
        // Flip a byte inside the stored payload (after LFH 30 + 16-byte name)
        bad_crc_zip[46 + 10] ^= 0xff;
        assert_eq!(
            extract_driver_zip(&bad_crc_zip, &tmp).unwrap_err(),
            DriverError::ZipUnsafe
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn elf64_full_header_16kb_align_and_nx_stack_enforced() {
        let valid = fake_aarch64_elf();
        assert!(is_valid_aarch64_elf(&valid));

        // Truncated (< 64 bytes) rejected (CR-m7)
        assert!(!is_valid_aarch64_elf(&valid[..32]));

        // Non-AArch64 rejected
        let mut x86_elf = valid.clone();
        x86_elf[18..20].copy_from_slice(&62u16.to_le_bytes());
        assert!(!is_valid_aarch64_elf(&x86_elf));

        // Executable PT_GNU_STACK rejected (CR-m7)
        let mut exec_stack = valid.clone();
        let p1 = 64 + 56;
        exec_stack[p1 + 4..p1 + 8].copy_from_slice(&7u32.to_le_bytes()); // PF_R | PF_W | PF_X
        assert!(!is_valid_aarch64_elf(&exec_stack));

        // 4 KiB PT_LOAD alignment rejected (must be multiple of 0x4000)
        let mut bad_align = valid;
        let p0 = 64;
        bad_align[p0 + 48..p0 + 56].copy_from_slice(&0x1000u64.to_le_bytes());
        assert!(!is_valid_aarch64_elf(&bad_align));
    }

    #[test]
    fn excessive_entries_rejected() {
        let tmp = std::env::temp_dir().join("xf7-turnip-test-count");
        let _ = fs::remove_dir_all(&tmp);
        let names: Vec<String> = (0..=MAX_ENTRY_COUNT).map(|i| format!("f{i}.txt")).collect();
        let entries: Vec<(&str, &[u8], u32)> = names
            .iter()
            .map(|n| (n.as_str(), b"x".as_slice(), 0))
            .collect();
        let zip = make_stored_zip(&entries);
        assert_eq!(
            extract_driver_zip(&zip, &tmp).unwrap_err(),
            DriverError::ZipUnsafe
        );
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn verified_unverified_mismatch_persistence_and_rollback() {
        let tmp = std::env::temp_dir().join("xf7-turnip-test-mgr-persist");
        let _ = fs::remove_dir_all(&tmp);
        let elf = fake_aarch64_elf();
        let zip = make_stored_zip(&[("vulkan.ad08xx.so", &elf, 0)]);
        let sha = sha256_hex(&zip);

        let mut mgr = DriverManager::new();
        // Legacy PENDING_M0_ARTIFACT_PIN sentinel MUST be rejected (AS-4).
        assert_eq!(
            mgr.import_zip_bytes(
                &zip,
                Some("PENDING_M0_ARTIFACT_PIN"),
                &tmp,
                Some("bad-sentinel"),
                None,
                "901c006e",
                true,
            )
            .unwrap_err(),
            DriverError::ShaMismatch
        );

        // Traversal driver_id_hint MUST be rejected (CR-M3).
        assert_eq!(
            mgr.import_zip_bytes(&zip, None, &tmp, Some(".."), None, "", false)
                .unwrap_err(),
            DriverError::InvalidArg
        );

        // Verified bundled driver.
        let bundled = mgr
            .import_zip_bytes(
                &zip,
                Some(&sha),
                &tmp,
                Some("bundled-a8xx"),
                None,
                "901c006e",
                true,
            )
            .expect("bundled import");
        assert_eq!(bundled.status, DriverVerifyStatus::Verified);

        // User-imported ZIP without expected SHA -> Unverified.
        let user = mgr
            .import_zip_bytes(&zip, None, &tmp, Some("user-custom"), None, "", false)
            .expect("user import");
        assert_eq!(user.status, DriverVerifyStatus::Unverified);

        // Open bundled succeeds and records atomic TU_DEBUG=sysmem flag without mutating environ.
        let ok_ptr = mgr
            .open_with_loader("bundled-a8xx", true, |_| {
                Ok(core::ptr::dangling_mut::<c_void>())
            })
            .expect("open bundled");
        assert!(!ok_ptr.is_null());
        assert!(mgr.tu_debug_sysmem());
        assert!(is_tu_debug_sysmem_enabled());

        // Reloading from disk simulates process restart (QA M-3).
        let reloaded = DriverManager::load_from_root(&tmp);
        assert_eq!(reloaded.list().len(), 2);
        assert_eq!(reloaded.active_driver_id(), Some("bundled-a8xx"));
        assert_eq!(reloaded.last_known_good_id(), Some("bundled-a8xx"));

        // Opening user driver fails -> rolls back active to last_known_good.
        mgr.select_active("user-custom").expect("select user");
        let load_err = mgr
            .open_with_loader("user-custom", false, |_| Err(DriverError::LoadFailed))
            .unwrap_err();
        assert_eq!(load_err, DriverError::LoadFailed);
        assert_eq!(mgr.active_driver_id(), Some("bundled-a8xx"));

        // Bundled cannot be deleted; user can be deleted.
        assert_eq!(
            mgr.delete("bundled-a8xx").unwrap_err(),
            DriverError::InvalidArg
        );
        mgr.delete("user-custom").expect("delete user");
        assert_eq!(mgr.list().len(), 1);
        assert!(mgr.list_to_json().contains("bundled-a8xx"));

        // Verify JSON escaping of control chars (< 0x20) (CR-m4 / AS-6).
        assert_eq!(escape_json("a\"b\\c\x07d"), "a\\\"b\\\\c\\u0007d");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn bundled_turnip_a8xx_pinned_zip_passes_full_validation() {
        let zip_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../../../app/src/main/assets/drivers/turnip-a8xx-pinned.zip");
        if !zip_path.is_file() {
            return;
        }
        let zip_bytes = fs::read(&zip_path).expect("read bundled zip");
        assert_eq!(
            sha256_hex(&zip_bytes),
            "27e400a39cae06ac22695d74b837449868f712c679662c5793776bd575eca3bd"
        );
        let tmp = std::env::temp_dir().join("xf7-turnip-bundled-real-test");
        let _ = fs::remove_dir_all(&tmp);
        let extracted = extract_driver_zip(&zip_bytes, &tmp).expect("extract bundled turnip");
        assert_eq!(extracted.entry_library_name, "vulkan.ad08xx.so");
        assert!(extracted.entry_library_path.is_file());
        let _ = fs::remove_dir_all(&tmp);
    }
}
