#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

pub mod adrenotools;
pub mod inflate;
pub mod meta_json;
pub mod sha256;
pub mod zip_safe;

use core::ffi::c_void;
#[cfg(unix)]
use core::ffi::{c_char, c_int};
use core::fmt::Write as _;
use core::sync::atomic::{AtomicBool, Ordering};
use std::collections::BTreeMap;
#[cfg(all(unix, not(target_os = "android")))]
use std::ffi::CString;
use std::fs::{self, File};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, RwLock};

pub use sha256::{sha256_bytes, sha256_hex};
pub use zip_safe::{
    crc32_ieee, extract_driver_zip, is_safe_so_basename, is_safe_zip_member_path,
    is_valid_aarch64_elf, sanitize_display,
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
/// Hex digits of the package SHA-256 in a user driver id: 128 bits.
const USER_ID_HEX_DIGITS: usize = 32;

include!(concat!(env!("OUT_DIR"), "/pinned_digests.rs"));

/// True when the APK's driver manifest pins the package with SHA-256 `sha` (lower-case hex).
fn is_app_pinned(sha: &str) -> bool {
    #[cfg(test)]
    if test_pins::contains(sha) {
        return true;
    }
    PINNED_ZIP_SHA256.contains(&sha)
}

/// Packages the tests treat as pinned in addition to the manifest's.
#[cfg(test)]
pub(crate) mod test_pins {
    use std::sync::Mutex;

    static EXTRA: Mutex<Vec<String>> = Mutex::new(Vec::new());

    pub fn allow(sha: &str) {
        EXTRA
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(sha.to_ascii_lowercase());
    }

    pub fn contains(sha: &str) -> bool {
        EXTRA
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .any(|s| s == sha)
    }
}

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
    /// SHA-256 of the entry library recorded at import; `None` for a registry line written by an
    /// older build, which cannot be opened until the package is imported again.
    pub library_sha256: Option<String>,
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
    /// Driver whose library this process has mapped; never unmapped before the process ends.
    loaded_driver_id: Option<String>,
}

fn loaded_reason(driver_id: &str) -> String {
    format!("driver {driver_id} is loaded in this process; restart the app first")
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
            loaded_driver_id: None,
        }
    }

    /// True when this process has mapped `driver_id`'s library.
    #[must_use]
    pub fn is_loaded(&self, driver_id: &str) -> bool {
        self.loaded_driver_id.as_deref() == Some(driver_id)
    }

    /// Makes the device's own driver the active one (ADR-0013 decision 3.4) and persists it.
    pub fn rollback_to_device_driver(&mut self) {
        self.active_driver_id = None;
        self.persist_registry();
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

    /// Imports and checks a Turnip ZIP package from raw bytes into `extract_root/<driver_id>/`.
    /// The import never changes the active driver.
    ///
    /// - `manifest_pinned`: the APK's own bundled package, pinned by its asset manifest.
    ///   `expected_sha256` is required and must match, and the archive's digest must be one the
    ///   manifest compiled into this build pins (`PINNED_ZIP_SHA256`); the driver is `Verified`
    ///   and bundled. This is the only way a driver becomes `Verified`.
    /// - Otherwise a user package: an `expected_sha256` the user typed only blocks a mismatch; the
    ///   driver is `Unverified` either way. Its id must not belong to a different package.
    ///
    /// A non-empty `expected_sha256` must be 64 hex digits equal to the archive's (`AS-4`).
    #[allow(clippy::missing_errors_doc, clippy::too_many_arguments)]
    pub fn import_zip_bytes(
        &mut self,
        zip_bytes: &[u8],
        expected_sha256: Option<&str>,
        extract_root: &Path,
        driver_id_hint: Option<&str>,
        display_name_hint: Option<&str>,
        mesa_commit: &str,
        manifest_pinned: bool,
    ) -> Result<DriverInfo, DriverError> {
        self.ensure_loaded_from_root(extract_root);

        let actual_sha = sha256_hex(zip_bytes);
        match expected_sha256.filter(|s| !s.is_empty()) {
            Some(expected)
                if is_valid_sha256_hex(expected) && expected.eq_ignore_ascii_case(&actual_sha) => {}
            Some(_) => {
                record_load_error("the package does not match the expected SHA-256".to_owned());
                return Err(DriverError::ShaMismatch);
            }
            None if manifest_pinned => {
                record_load_error("a pinned package needs its manifest SHA-256".to_owned());
                return Err(DriverError::ShaMismatch);
            }
            None => {}
        }
        // The caller's flag alone is not trusted: the digest must be one this build pins.
        if manifest_pinned && !is_app_pinned(&actual_sha) {
            record_load_error("the package is not one this app's driver manifest pins".to_owned());
            return Err(DriverError::ShaMismatch);
        }
        let status = if manifest_pinned {
            DriverVerifyStatus::Verified
        } else {
            DriverVerifyStatus::Unverified
        };

        let driver_id = match driver_id_hint.filter(|s| !s.is_empty()) {
            Some(id) if is_safe_driver_id(id) => id.to_owned(),
            Some(_) => return Err(DriverError::InvalidArg),
            None => format!("user-turnip-{}", &actual_sha[..USER_ID_HEX_DIGITS]),
        };

        let dest_dir = extract_root.join(&driver_id);
        if dest_dir.parent() != Some(extract_root) {
            return Err(DriverError::InvalidArg);
        }
        if self.is_loaded(&driver_id) {
            record_load_error(loaded_reason(&driver_id));
            return Err(DriverError::InvalidArg);
        }
        if let Some(existing) = self.drivers.get(&driver_id) {
            // An app update may replace its own pinned package; a user package never replaces
            // another one silently.
            if !manifest_pinned && !existing.sha256_hex.eq_ignore_ascii_case(&actual_sha) {
                record_load_error(format!(
                    "driver {driver_id} is already installed from a different package; delete it first"
                ));
                return Err(DriverError::InvalidArg);
            }
        }

        let extracted = extract_driver_zip(zip_bytes, &dest_dir)?;

        let display_name = display_name_hint
            .map(sanitize_display)
            .filter(|s| !s.is_empty())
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
            library_sha256: Some(extracted.library_sha256),
            driver_dir: dest_dir,
            status,
            is_bundled: manifest_pinned,
        };

        self.drivers.insert(driver_id.clone(), info.clone());
        if manifest_pinned && self.last_known_good_id.is_none() {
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
        if self.is_loaded(driver_id) {
            record_load_error(loaded_reason(driver_id));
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
            self.active_driver_id = None;
        }
        if self.last_known_good_id.as_deref() == Some(driver_id) {
            self.last_known_good_id = None;
        }
        self.persist_registry();
        Ok(())
    }

    /// Resolves the driver to open, records `TU_DEBUG=sysmem` toggle atomically, re-checks the
    /// library digest recorded at import, and invokes `loader`. On any failure the device's own
    /// driver becomes active (ADR-0013 decision 3.4); `last_known_good_id` is information only.
    #[allow(clippy::missing_errors_doc)]
    pub fn open_with_loader<F>(
        &mut self,
        driver_id: &str,
        enable_sysmem_fallback: bool,
        loader: F,
    ) -> Result<*mut c_void, DriverError>
    where
        F: FnOnce(&DriverInfo) -> Result<*mut c_void, DriverError>,
    {
        let result = self.open_checked(driver_id, enable_sysmem_fallback, loader);
        match &result {
            Ok(_) => {
                self.loaded_driver_id.clone_from(&self.active_driver_id);
                self.persist_registry();
            }
            Err(_) => self.rollback_to_device_driver(),
        }
        result
    }

    fn open_checked<F>(
        &mut self,
        driver_id: &str,
        enable_sysmem_fallback: bool,
        loader: F,
    ) -> Result<*mut c_void, DriverError>
    where
        F: FnOnce(&DriverInfo) -> Result<*mut c_void, DriverError>,
    {
        let target_id = if driver_id.is_empty() {
            self.active_driver_id
                .clone()
                .ok_or(DriverError::InvalidArg)?
        } else {
            driver_id.to_owned()
        };

        let Some(info) = self.drivers.get(&target_id).cloned() else {
            record_load_error(format!("driver {target_id} is not installed"));
            return Err(DriverError::InvalidArg);
        };
        if info.status == DriverVerifyStatus::Mismatch {
            record_load_error(format!(
                "driver {target_id} does not match its expected SHA-256"
            ));
            return Err(DriverError::ShaMismatch);
        }
        verify_library_digest(&info)?;

        self.tu_debug_sysmem = enable_sysmem_fallback;
        apply_tu_debug_env(enable_sysmem_fallback);

        let handle = loader(&info)?;
        self.active_driver_id = Some(target_id.clone());
        if info.status == DriverVerifyStatus::Verified {
            self.last_known_good_id = Some(target_id);
        }
        Ok(handle)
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
                "{{\"driver_id\":\"{}\",\"display_name\":\"{}\",\"sha256\":\"{}\",\"mesa_commit\":\"{}\",\"library\":\"{}\",\"status\":\"{}\",\"bundled\":{},\"active\":{},\"loaded\":{}}}",
                escape_json(&d.driver_id),
                escape_json(&d.display_name),
                escape_json(&d.sha256_hex),
                escape_json(&d.mesa_commit),
                escape_json(&d.entry_library_name),
                d.status.as_str(),
                d.is_bundled,
                active,
                self.is_loaded(&d.driver_id),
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

/// Re-reads the entry library and compares its SHA-256 with the digest recorded at import
/// (ADR-0013 decision 2.2), recording the reason on failure.
fn verify_library_digest(info: &DriverInfo) -> Result<(), DriverError> {
    let name = &info.entry_library_name;
    let Some(expected) = info.library_sha256.as_deref() else {
        record_load_error(format!(
            "driver {} was imported by an older version; import it again",
            info.driver_id
        ));
        return Err(DriverError::LoadFailed);
    };
    let Ok(bytes) = fs::read(&info.entry_library_path) else {
        record_load_error(format!("driver library {name} could not be read"));
        return Err(DriverError::IoError);
    };
    if !is_valid_aarch64_elf(&bytes) {
        record_load_error(format!(
            "driver library {name} is not an arm64 shared library with 16 KiB aligned segments and a non-executable stack"
        ));
        return Err(DriverError::ElfInvalid);
    }
    if !sha256_hex(&bytes).eq_ignore_ascii_case(expected) {
        record_load_error(format!(
            "driver library {name} changed on disk since it was imported"
        ));
        return Err(DriverError::ShaMismatch);
    }
    Ok(())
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
            "    {{\"driver_id\":\"{}\",\"display_name\":\"{}\",\"sha256\":\"{}\",\"mesa_commit\":\"{}\",\"library\":\"{}\",\"library_sha256\":\"{}\",\"status\":\"{}\",\"bundled\":{}}}{comma}",
            escape_json(&d.driver_id),
            escape_json(&d.display_name),
            escape_json(&d.sha256_hex),
            escape_json(&d.mesa_commit),
            escape_json(&d.entry_library_name),
            escape_json(d.library_sha256.as_deref().unwrap_or("")),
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
            let library_sha256 = extract_json_str_field(trimmed, "library_sha256")
                .filter(|s| is_valid_sha256_hex(s))
                .map(|s| s.to_ascii_lowercase());
            let is_bundled = extract_json_bool_field(trimmed, "bundled").unwrap_or(false);
            // Verified needs the library digest and the manifest pin: a line written before the
            // digest existed, or a user package an older build marked verified from a typed
            // SHA-256, is not trusted.
            let status = match extract_json_str_field(trimmed, "status")
                .and_then(|s| DriverVerifyStatus::from_str(&s))
            {
                Some(DriverVerifyStatus::Verified) if library_sha256.is_none() || !is_bundled => {
                    DriverVerifyStatus::Unverified
                }
                Some(s) => s,
                None => DriverVerifyStatus::Unverified,
            };
            drivers.insert(
                driver_id.clone(),
                DriverInfo {
                    driver_id,
                    display_name,
                    sha256_hex,
                    mesa_commit,
                    entry_library_name: library,
                    entry_library_path,
                    library_sha256,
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

/// Opens the Vulkan loader for an installed driver whose digest was already re-checked.
///
/// On Android this is the hooked loader of libadrenotools (`adrenotools::open_libvulkan`), with
/// `native_lib_dir` as its hook directory and the driver's own directory as `customDriverDir`.
/// Elsewhere it is the host test path, `dlopen` of the entry library. Never links or opens
/// `libvulkan.so` itself (`GATE-C6`).
///
/// # Errors
/// `LoadFailed` (or `InvalidArg`) with the reason recorded for `last_load_error`.
#[cfg(target_os = "android")]
pub fn open_driver_loader(
    info: &DriverInfo,
    native_lib_dir: Option<&Path>,
) -> Result<*mut c_void, DriverError> {
    adrenotools::open_libvulkan(
        native_lib_dir.unwrap_or_else(|| Path::new("")),
        &info.driver_dir,
        &info.entry_library_name,
    )
}

/// Host test path; see the Android variant.
///
/// # Errors
/// `LoadFailed` when the library cannot be opened or lacks `vkGetInstanceProcAddr`.
#[cfg(not(target_os = "android"))]
pub fn open_driver_loader(
    info: &DriverInfo,
    native_lib_dir: Option<&Path>,
) -> Result<*mut c_void, DriverError> {
    dlopen_turnip_library_with_dir(&info.entry_library_path, native_lib_dir)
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
#[cfg(unix)]
fn missing_loader_symbol_reason(library: &str) -> String {
    format!(
        "driver library {library} exports no vkGetInstanceProcAddr (a Mesa HAL module exports only HMI), so it cannot be used as a Vulkan loader"
    )
}

static LAST_LOAD_ERROR: Mutex<String> = Mutex::new(String::new());

pub(crate) fn record_load_error(reason: String) {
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

/// Convenience wrapper without `native_lib_dir` (host test path only).
#[cfg(not(target_os = "android"))]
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
        let _serial = reason_lock();
        // libc exports neither vkGetInstanceProcAddr nor any Vulkan symbol.
        let rc = dlopen_turnip_library(Path::new("libc.so.6"));
        assert_eq!(rc, Err(DriverError::LoadFailed));
        let reason = last_load_error();
        assert!(reason.contains("vkGetInstanceProcAddr"), "{reason}");
        assert!(reason.contains("HMI"), "{reason}");
    }

    fn make_stored_zip(entries: &[(&str, &[u8], u32)]) -> Vec<u8> {
        zip_safe::test_support::stored_zip(entries)
    }

    /// A minimal `AArch64` HAL module: 16 KiB `PT_LOAD`, NX stack, `HMI`, allowed `DT_NEEDED`.
    fn fake_aarch64_elf() -> Vec<u8> {
        zip_safe::test_support::turnip_like_elf()
    }

    fn reason_lock() -> std::sync::MutexGuard<'static, ()> {
        zip_safe::test_support::REASON_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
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
        test_pins::allow(&sha);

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
        assert_eq!(mgr.active_driver_id(), None, "an import never activates");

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

        // Opening user driver fails -> rolls back to the device driver, not last_known_good.
        mgr.select_active("user-custom").expect("select user");
        let load_err = mgr
            .open_with_loader("user-custom", false, |_| Err(DriverError::LoadFailed))
            .unwrap_err();
        assert_eq!(load_err, DriverError::LoadFailed);
        assert_eq!(mgr.active_driver_id(), None);
        assert_eq!(mgr.last_known_good_id(), Some("bundled-a8xx"));
        assert_eq!(DriverManager::load_from_root(&tmp).active_driver_id(), None);

        // The opened driver is reported loaded and cannot be replaced until the app restarts.
        assert!(mgr
            .list_to_json()
            .contains("\"active\":false,\"loaded\":true"));
        {
            let _serial = reason_lock();
            assert_eq!(
                mgr.import_zip_bytes(&zip, Some(&sha), &tmp, Some("bundled-a8xx"), None, "", true)
                    .unwrap_err(),
                DriverError::InvalidArg
            );
            assert_eq!(
                last_load_error(),
                "driver bundled-a8xx is loaded in this process; restart the app first"
            );
        }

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
    fn only_the_manifest_pin_yields_verified_and_imports_never_activate() {
        let tmp = std::env::temp_dir().join(format!("xf7-turnip-pin-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        // Unique to this test: no other test may pin it.
        let zip = make_stored_zip(&[
            ("vulkan.ad08xx.so", &fake_aarch64_elf(), 0),
            ("notes.txt", b"pin test", 0),
        ]);
        let sha = sha256_hex(&zip);
        let wrong = "0".repeat(64);
        let mut mgr = DriverManager::new();
        let _serial = reason_lock();

        let typed = mgr
            .import_zip_bytes(
                &zip,
                Some(&sha.to_ascii_uppercase()),
                &tmp,
                None,
                None,
                "",
                false,
            )
            .expect("user import with a matching typed digest");
        assert_eq!(typed.status, DriverVerifyStatus::Unverified);
        assert!(!typed.is_bundled);
        assert_eq!(mgr.active_driver_id(), None);
        assert_eq!(mgr.last_known_good_id(), None);

        assert_eq!(
            mgr.import_zip_bytes(&zip, Some(&wrong), &tmp, Some("typo"), None, "", false)
                .unwrap_err(),
            DriverError::ShaMismatch
        );
        assert_eq!(
            last_load_error(),
            "the package does not match the expected SHA-256"
        );
        assert_eq!(
            mgr.import_zip_bytes(&zip, None, &tmp, Some("pinned"), None, "", true)
                .unwrap_err(),
            DriverError::ShaMismatch
        );
        assert!(!tmp.join("typo").exists() && !tmp.join("pinned").exists());

        // The caller's flag is not enough: the digest must be one this build pins.
        assert_eq!(
            mgr.import_zip_bytes(&zip, Some(&sha), &tmp, Some("pinned"), None, "", true)
                .unwrap_err(),
            DriverError::ShaMismatch
        );
        assert_eq!(
            last_load_error(),
            "the package is not one this app's driver manifest pins"
        );
        assert!(!tmp.join("pinned").exists());
        test_pins::allow(&sha);

        let pinned = mgr
            .import_zip_bytes(&zip, Some(&sha), &tmp, Some("pinned"), None, "", true)
            .expect("pinned import");
        assert_eq!(pinned.status, DriverVerifyStatus::Verified);
        assert!(pinned.is_bundled);
        assert_eq!(mgr.active_driver_id(), None);
        assert_eq!(mgr.last_known_good_id(), Some("pinned"));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn user_ids_carry_128_bits_and_never_replace_a_different_package() {
        let tmp = std::env::temp_dir().join(format!("xf7-turnip-ids-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let elf = fake_aarch64_elf();
        let first = make_stored_zip(&[("vulkan.ad08xx.so", &elf, 0)]);
        let meta = br#"{"libraryName":"vulkan.ad08xx.so"}"#;
        let second = make_stored_zip(&[("meta.json", meta, 0), ("vulkan.ad08xx.so", &elf, 0)]);
        let mut mgr = DriverManager::new();
        let _serial = reason_lock();

        let auto = mgr
            .import_zip_bytes(&first, None, &tmp, None, None, "", false)
            .expect("import");
        assert_eq!(
            auto.driver_id,
            format!("user-turnip-{}", &sha256_hex(&first)[..32])
        );

        mgr.import_zip_bytes(&first, None, &tmp, Some("mine"), None, "", false)
            .expect("first package");
        mgr.import_zip_bytes(&first, None, &tmp, Some("mine"), None, "", false)
            .expect("the same package again");
        assert_eq!(
            mgr.import_zip_bytes(&second, None, &tmp, Some("mine"), None, "", false)
                .unwrap_err(),
            DriverError::InvalidArg
        );
        assert_eq!(
            last_load_error(),
            "driver mine is already installed from a different package; delete it first"
        );
        assert_eq!(
            mgr.list()
                .iter()
                .find(|d| d.driver_id == "mine")
                .map(|d| d.sha256_hex.clone()),
            Some(sha256_hex(&first))
        );

        // An app update may replace its own pinned package.
        test_pins::allow(&sha256_hex(&first));
        test_pins::allow(&sha256_hex(&second));
        mgr.import_zip_bytes(
            &first,
            Some(&sha256_hex(&first)),
            &tmp,
            Some("app"),
            None,
            "",
            true,
        )
        .expect("pinned v1");
        let v2 = mgr
            .import_zip_bytes(
                &second,
                Some(&sha256_hex(&second)),
                &tmp,
                Some("app"),
                None,
                "",
                true,
            )
            .expect("pinned v2");
        assert_eq!(v2.sha256_hex, sha256_hex(&second));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn display_names_lose_invisible_characters() {
        let tmp = std::env::temp_dir().join(format!("xf7-turnip-name-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let zip = make_stored_zip(&[("vulkan.ad08xx.so", &fake_aarch64_elf(), 0)]);
        let mut mgr = DriverManager::new();
        let info = mgr
            .import_zip_bytes(
                &zip,
                None,
                &tmp,
                Some("n"),
                Some("My\u{202e} driver\n"),
                "",
                false,
            )
            .expect("import");
        assert_eq!(info.display_name, "My driver");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_user_driver_an_older_build_marked_verified_loads_as_unverified() {
        let root = std::env::temp_dir().join(format!("xf7-reg-typed-{}", std::process::id()));
        let _ = manager_with(&root, "typed");
        let reg = root.join(REGISTRY_FILENAME);
        let text = fs::read_to_string(&reg).expect("registry");
        assert!(text.contains("\"bundled\":false"));
        fs::write(
            &reg,
            text.replace("\"status\":\"unverified\"", "\"status\":\"verified\""),
        )
        .expect("write registry");
        let reloaded = DriverManager::load_from_root(&root);
        assert_eq!(reloaded.list()[0].status, DriverVerifyStatus::Unverified);
        let _ = fs::remove_dir_all(&root);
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
        let library = fs::read(&extracted.entry_library_path).expect("read library");
        assert_eq!(extracted.library_sha256, sha256_hex(&library));
        let symbols = zip_safe::read_hal_module_symbols(&library).expect("dynamic section");
        assert!(symbols.defines_hmi);
        assert_eq!(symbols.needed.len(), zip_safe::ALLOWED_DT_NEEDED.len());
        assert!(symbols
            .needed
            .iter()
            .all(|n| zip_safe::ALLOWED_DT_NEEDED.contains(&n.as_str())));
        let _ = fs::remove_dir_all(&tmp);

        // The manifest compiled into this build pins exactly the bundled package.
        assert_eq!(PINNED_ZIP_SHA256, [sha256_hex(&zip_bytes).as_str()]);
        let root =
            std::env::temp_dir().join(format!("xf7-turnip-bundled-pin-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let info = DriverManager::new()
            .import_zip_bytes(
                &zip_bytes,
                Some(PINNED_ZIP_SHA256[0]),
                &root,
                Some("turnip-a8xx-v26.0.0-rc08"),
                None,
                "",
                true,
            )
            .expect("pinned bundled import");
        assert_eq!(info.status, DriverVerifyStatus::Verified);
        let _ = fs::remove_dir_all(&root);
    }

    /// Imports a synthetic package as `id` into `root` and returns the manager.
    fn manager_with(root: &Path, id: &str) -> DriverManager {
        let _ = fs::remove_dir_all(root);
        let zip = make_stored_zip(&[("vulkan.ad08xx.so", &fake_aarch64_elf(), 0)]);
        let mut mgr = DriverManager::new();
        mgr.import_zip_bytes(&zip, None, root, Some(id), None, "", false)
            .expect("import");
        mgr
    }

    #[test]
    fn registry_round_trips_the_library_digest() {
        let root = std::env::temp_dir().join(format!("xf7-reg-digest-{}", std::process::id()));
        let mgr = manager_with(&root, "digest");
        let want = sha256_hex(&fake_aarch64_elf());
        assert_eq!(mgr.list()[0].library_sha256.as_deref(), Some(want.as_str()));
        let reloaded = DriverManager::load_from_root(&root);
        assert_eq!(
            reloaded.list()[0].library_sha256.as_deref(),
            Some(want.as_str())
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_registry_line_without_a_digest_is_unverified_and_cannot_open() {
        let root = std::env::temp_dir().join(format!("xf7-reg-legacy-{}", std::process::id()));
        let _ = manager_with(&root, "legacy");
        let reg = root.join(REGISTRY_FILENAME);
        let text = fs::read_to_string(&reg).expect("registry");
        let start = text.find(",\"library_sha256\":\"").expect("field");
        let end = start + ",\"library_sha256\":\"".len() + 64 + 1;
        let legacy = format!("{}{}", &text[..start], &text[end..])
            .replace("\"status\":\"unverified\"", "\"status\":\"verified\"");
        fs::write(&reg, legacy).expect("write legacy registry");

        let mut mgr = DriverManager::load_from_root(&root);
        let info = &mgr.list()[0];
        assert_eq!(info.library_sha256, None);
        assert_eq!(info.status, DriverVerifyStatus::Unverified);
        let _serial = reason_lock();
        let mut called = false;
        let err = mgr
            .open_with_loader("legacy", false, |_| {
                called = true;
                Ok(core::ptr::dangling_mut::<c_void>())
            })
            .unwrap_err();
        assert_eq!(err, DriverError::LoadFailed);
        assert!(!called);
        assert_eq!(
            last_load_error(),
            "driver legacy was imported by an older version; import it again"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_library_changed_after_import_is_refused_before_loading() {
        let root = std::env::temp_dir().join(format!("xf7-reg-tamper-{}", std::process::id()));
        let mut mgr = manager_with(&root, "tamper");
        mgr.select_active("tamper").expect("select");
        let path = mgr.list()[0].entry_library_path.clone();
        let mut bytes = fs::read(&path).expect("read");
        *bytes.last_mut().expect("non-empty") ^= 0xff;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("chmod");
        }
        #[cfg(not(unix))]
        {
            let mut perms = fs::metadata(&path).expect("meta").permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            fs::set_permissions(&path, perms).expect("writable");
        }
        fs::write(&path, &bytes).expect("tamper");

        let _serial = reason_lock();
        let mut called = false;
        let err = mgr
            .open_with_loader("tamper", false, |_| {
                called = true;
                Ok(core::ptr::dangling_mut::<c_void>())
            })
            .unwrap_err();
        assert_eq!(err, DriverError::ShaMismatch);
        assert!(!called);
        assert_eq!(
            last_load_error(),
            "driver library vulkan.ad08xx.so changed on disk since it was imported"
        );
        assert_eq!(mgr.active_driver_id(), None);
        assert!(!mgr.is_loaded("tamper"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_loaded_driver_cannot_be_deleted() {
        let root = std::env::temp_dir().join(format!("xf7-reg-loaded-{}", std::process::id()));
        let mut mgr = manager_with(&root, "inuse");
        let info = mgr.list()[0].clone();
        mgr.open_with_loader("inuse", false, |opened| {
            assert_eq!(opened.driver_dir, info.driver_dir);
            assert_eq!(opened.entry_library_name, "vulkan.ad08xx.so");
            Ok(core::ptr::dangling_mut::<c_void>())
        })
        .expect("open");
        assert!(mgr.is_loaded("inuse"));
        let _serial = reason_lock();
        assert_eq!(mgr.delete("inuse").unwrap_err(), DriverError::InvalidArg);
        assert_eq!(
            last_load_error(),
            "driver inuse is loaded in this process; restart the app first"
        );
        assert!(info.entry_library_path.is_file());
        let _ = fs::remove_dir_all(&root);
    }
}
