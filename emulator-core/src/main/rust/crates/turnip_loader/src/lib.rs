#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

pub mod inflate;
pub mod sha256;
pub mod zip_safe;

use core::ffi::{c_char, c_int, c_void};
use core::fmt::Write as _;
use std::collections::BTreeMap;
use std::ffi::CString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

pub use sha256::{sha256_bytes, sha256_hex};
pub use zip_safe::{extract_driver_zip, is_safe_zip_member_path, is_valid_aarch64_elf};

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

/// Verification status of a Turnip A8xx Vulkan driver package (`FR-DRV-2`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriverVerifyStatus {
    Verified = 0,
    Unverified = 1,
    Mismatch = 2,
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
    pub status: DriverVerifyStatus,
    pub is_bundled: bool,
}

/// Manages installed Turnip Vulkan drivers, active selection, and rollback to last known-good.
#[derive(Debug, Default)]
pub struct DriverManager {
    drivers: BTreeMap<String, DriverInfo>,
    active_driver_id: Option<String>,
    last_known_good_id: Option<String>,
    tu_debug_sysmem: bool,
}

impl DriverManager {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            drivers: BTreeMap::new(),
            active_driver_id: None,
            last_known_good_id: None,
            tu_debug_sysmem: false,
        }
    }

    /// Imports and verifies a Turnip ZIP package from raw bytes into `extract_root/<driver_id>/`.
    ///
    /// - If `expected_sha256` is `Some(hex)` and matches: `DriverVerifyStatus::Verified`.
    /// - If `expected_sha256` is `Some(hex)` and does NOT match: returns `Err(DriverError::ShaMismatch)`
    ///   without extracting or registering.
    /// - If `expected_sha256` is `None` (user-imported ZIP): `DriverVerifyStatus::Unverified`.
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
        let actual_sha = sha256_hex(zip_bytes);
        let status =
            match expected_sha256.filter(|s| !s.is_empty() && *s != "PENDING_M0_ARTIFACT_PIN") {
                Some(expected) => {
                    if expected.eq_ignore_ascii_case(&actual_sha) {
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
        let extracted = extract_driver_zip(zip_bytes, &dest_dir).inspect_err(|_| {
            let _ = fs::remove_dir_all(&dest_dir);
        })?;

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
        Ok(())
    }

    /// Deletes a user-imported driver (refuses deleting a bundled driver).
    #[allow(clippy::missing_errors_doc)]
    pub fn delete(&mut self, driver_id: &str) -> Result<(), DriverError> {
        let Some(info) = self.drivers.get(driver_id) else {
            return Err(DriverError::InvalidArg);
        };
        if info.is_bundled {
            return Err(DriverError::InvalidArg);
        }
        let dir = info.entry_library_path.parent().map(Path::to_path_buf);
        self.drivers.remove(driver_id);
        if let Some(d) = dir {
            let _ = fs::remove_dir_all(d);
        }
        if self.active_driver_id.as_deref() == Some(driver_id) {
            self.active_driver_id = self.last_known_good_id.clone();
        }
        Ok(())
    }

    /// Resolves the driver to open, applies `TU_DEBUG=sysmem` toggle, and invokes `loader`.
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
                self.last_known_good_id = Some(target_id);
                Ok(handle)
            }
            Err(e) => {
                if let Some(ref good) = self.last_known_good_id {
                    self.active_driver_id = Some(good.clone());
                }
                Err(e)
            }
        }
    }

    /// Serializes registered drivers to a compact JSON array for JNI/UI consumption.
    #[must_use]
    pub fn list_to_json(&self) -> String {
        let mut out = String::from("[");
        for (i, d) in self.drivers.values().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let active = self.active_driver_id.as_deref() == Some(d.driver_id.as_str());
            let status_str = match d.status {
                DriverVerifyStatus::Verified => "verified",
                DriverVerifyStatus::Unverified => "unverified",
                DriverVerifyStatus::Mismatch => "mismatch",
            };
            let _ = write!(
                out,
                "{{\"driver_id\":\"{}\",\"display_name\":\"{}\",\"sha256\":\"{}\",\"mesa_commit\":\"{}\",\"library\":\"{}\",\"status\":\"{}\",\"bundled\":{},\"active\":{}}}",
                escape_json(&d.driver_id),
                escape_json(&d.display_name),
                d.sha256_hex,
                escape_json(&d.mesa_commit),
                escape_json(&d.entry_library_name),
                status_str,
                d.is_bundled,
                active,
            );
        }
        out.push(']');
        out
    }
}

fn is_safe_driver_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
        })
}

fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

/// Sets or clears `TU_DEBUG=sysmem` prior to `dlopen` (`FR-DRV-4`).
pub fn apply_tu_debug_env(enable_sysmem: bool) {
    #[cfg(unix)]
    {
        extern "C" {
            fn setenv(name: *const c_char, value: *const c_char, overwrite: c_int) -> c_int;
            fn unsetenv(name: *const c_char) -> c_int;
        }
        let key = c"TU_DEBUG";
        if enable_sysmem {
            let val = c"sysmem";
            // SAFETY: key and val are valid NUL-terminated static C strings; called on control plane before dlopen.
            unsafe {
                let _ = setenv(key.as_ptr(), val.as_ptr(), 1);
            }
        } else {
            // SAFETY: key is a valid NUL-terminated static C string; called on control plane before dlopen.
            unsafe {
                let _ = unsetenv(key.as_ptr());
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = enable_sysmem;
    }
}

/// Opens a Turnip ICD shared object with `dlopen(RTLD_LOCAL | RTLD_NOW)` and resolves
/// `vkGetInstanceProcAddr` via `dlsym`. Never links or opens `libvulkan.so` (`GATE-C6`).
#[cfg(unix)]
#[allow(clippy::missing_errors_doc)]
pub fn dlopen_turnip_library(so_path: &Path) -> Result<*mut c_void, DriverError> {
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
        return Err(DriverError::LoadFailed);
    }
    Ok(handle)
}

#[cfg(not(unix))]
#[allow(clippy::missing_errors_doc)]
pub fn dlopen_turnip_library(_so_path: &Path) -> Result<*mut c_void, DriverError> {
    Err(DriverError::LoadFailed)
}

static GLOBAL_DRIVER_MGR: OnceLock<RwLock<DriverManager>> = OnceLock::new();

/// Accesses the global `DriverManager` singleton.
pub fn global_driver_manager() -> &'static RwLock<DriverManager> {
    GLOBAL_DRIVER_MGR.get_or_init(|| RwLock::new(DriverManager::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::cast_possible_truncation)]
    fn make_stored_zip(entries: &[(&str, &[u8], u32)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for &(name, data, ext_attr) in entries {
            let lfh_off = out.len() as u32;
            let name_b = name.as_bytes();
            let sz = data.len() as u32;
            // Local file header
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes()); // version needed
            out.extend_from_slice(&0u16.to_le_bytes()); // flags
            out.extend_from_slice(&0u16.to_le_bytes()); // stored
            out.extend_from_slice(&0u16.to_le_bytes()); // mtime
            out.extend_from_slice(&0u16.to_le_bytes()); // mdate
            out.extend_from_slice(&0u32.to_le_bytes()); // crc32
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
            cd.extend_from_slice(&0u32.to_le_bytes());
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

    fn fake_aarch64_elf() -> Vec<u8> {
        let mut elf = vec![0u8; 64];
        elf[0..4].copy_from_slice(&[0x7f, b'E', b'L', b'F']);
        elf[4] = 2; // ELFCLASS64
        elf[5] = 1; // ELFDATA2LSB
        elf[16..18].copy_from_slice(&3u16.to_le_bytes()); // ET_DYN
        elf[18..20].copy_from_slice(&183u16.to_le_bytes()); // EM_AARCH64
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
    fn zip_slip_and_symlink_rejected() {
        assert!(is_safe_zip_member_path("libvulkan_freedreno.so"));
        assert!(!is_safe_zip_member_path("../evil.so"));
        assert!(!is_safe_zip_member_path("/etc/passwd"));

        let tmp = std::env::temp_dir().join("xf7-turnip-test-unsafe");
        let _ = fs::remove_dir_all(&tmp);
        let elf = fake_aarch64_elf();
        let bad_path_zip = make_stored_zip(&[("../evil.so", &elf, 0)]);
        assert_eq!(
            extract_driver_zip(&bad_path_zip, &tmp).unwrap_err(),
            DriverError::ZipUnsafe
        );

        let symlink_attr = u32::from(0o120_777u16) << 16;
        let symlink_zip = make_stored_zip(&[("libvulkan_freedreno.so", &elf, symlink_attr)]);
        assert_eq!(
            extract_driver_zip(&symlink_zip, &tmp).unwrap_err(),
            DriverError::ZipUnsafe
        );
        let _ = fs::remove_dir_all(&tmp);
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
    fn non_aarch64_elf_rejected() {
        let tmp = std::env::temp_dir().join("xf7-turnip-test-x86");
        let _ = fs::remove_dir_all(&tmp);
        let mut x86_elf = fake_aarch64_elf();
        x86_elf[18..20].copy_from_slice(&62u16.to_le_bytes()); // EM_X86_64
        let zip = make_stored_zip(&[("libvulkan_freedreno.so", &x86_elf, 0)]);
        assert_eq!(
            extract_driver_zip(&zip, &tmp).unwrap_err(),
            DriverError::ElfInvalid
        );
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn verified_unverified_mismatch_and_rollback_state_machine() {
        let tmp = std::env::temp_dir().join("xf7-turnip-test-mgr");
        let _ = fs::remove_dir_all(&tmp);
        let elf = fake_aarch64_elf();
        let zip = make_stored_zip(&[("libvulkan_freedreno.so", &elf, 0)]);
        let sha = sha256_hex(&zip);

        let mut mgr = DriverManager::new();
        // Explicit SHA mismatch refuses to import.
        let err = mgr
            .import_zip_bytes(
                &zip,
                Some("0000000000000000000000000000000000000000000000000000000000000000"),
                &tmp,
                Some("bad-sha"),
                None,
                "901c006e",
                true,
            )
            .unwrap_err();
        assert_eq!(err, DriverError::ShaMismatch);
        assert!(mgr.list().is_empty());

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

        // Open bundled succeeds and propagates TU_DEBUG=sysmem.
        let ok_ptr = mgr
            .open_with_loader("bundled-a8xx", true, |_| {
                Ok(core::ptr::dangling_mut::<c_void>())
            })
            .expect("open bundled");
        assert!(!ok_ptr.is_null());
        assert!(mgr.tu_debug_sysmem());
        assert_eq!(std::env::var("TU_DEBUG").as_deref(), Ok("sysmem"));

        // Opening user driver fails -> rolls back active to last_known_good (bundled-a8xx).
        mgr.select_active("user-custom").expect("select user");
        let load_err = mgr
            .open_with_loader("user-custom", false, |_| Err(DriverError::LoadFailed))
            .unwrap_err();
        assert_eq!(load_err, DriverError::LoadFailed);
        assert_eq!(mgr.active_driver_id(), Some("bundled-a8xx"));
        assert!(std::env::var("TU_DEBUG").is_err());

        // Cannot delete bundled driver; can delete user driver.
        assert_eq!(mgr.delete("bundled-a8xx"), Err(DriverError::InvalidArg));
        assert!(mgr.delete("user-custom").is_ok());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn real_bundled_turnip_a8xx_zip_verifies_and_extracts() {
        let zip_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../../../app/src/main/assets/drivers/turnip-a8xx-pinned.zip");
        assert!(
            zip_path.exists(),
            "bundled Turnip A8xx ZIP must exist at {}",
            zip_path.display()
        );
        let bytes = fs::read(&zip_path).expect("read bundled zip");
        let expected = "27e400a39cae06ac22695d74b837449868f712c679662c5793776bd575eca3bd";
        assert_eq!(sha256_hex(&bytes), expected);

        let tmp = std::env::temp_dir().join("xf7-turnip-test-real");
        let _ = fs::remove_dir_all(&tmp);
        let mut mgr = DriverManager::new();
        let info = mgr
            .import_zip_bytes(
                &bytes,
                Some(expected),
                &tmp,
                Some("turnip-a8xx-v26.0.0-rc08"),
                None,
                "901c006e67bd5e467071c3643a95a618215b1020",
                true,
            )
            .expect("real Turnip A8xx ZIP must extract and pass ELF64 AArch64 validation");
        assert_eq!(info.status, DriverVerifyStatus::Verified);
        assert_eq!(info.entry_library_name, "vulkan.ad08xx.so");
        assert!(info.entry_library_path.exists());
        let _ = fs::remove_dir_all(&tmp);
    }
}
