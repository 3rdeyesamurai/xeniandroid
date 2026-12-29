//! Opens a custom Turnip driver through the vendored libadrenotools (ADR-0013 decision 2).
//!
//! `libadrenotools.so` is `dlopen`ed at run time, only when a custom driver is selected; nothing
//! links it. `adrenotools_open_libvulkan` returns a private, hooked copy of the system Vulkan
//! loader whose HAL lookup loads the driver from `<filesDir>/drivers/<id>/`. A non-null handle
//! does not prove the driver loaded (the hook falls back to the device's own driver silently);
//! the runtime's probe decides that from `VkPhysicalDeviceDriverProperties::driverID`.

use std::path::Path;

/// The libraries libadrenotools needs in `nativeLibraryDir` (its `hookLibDir`).
pub const HOOK_LIBRARIES: [&str; 3] = ["libadrenotools.so", "libmain_hook.so", "libhook_impl.so"];

/// `ADRENOTOOLS_DRIVER_CUSTOM` from `include/adrenotools/driver.h`.
pub const ADRENOTOOLS_DRIVER_CUSTOM: i32 = 1 << 0;

/// Reason recorded when `adrenotools_open_libvulkan` returns null.
pub const OPEN_FAILED_REASON: &str = "libadrenotools could not create the hooked Vulkan loader (the linker namespace bypass is unavailable on this Android build, or a hook library failed to load; see logcat tags hook_impl and linkernsbypass)";

/// Reason recorded when the kill switch is set.
pub const KILL_SWITCH_REASON: &str = "custom drivers are turned off by debug.xf7.custom_driver=0";

/// The kill-switch decision for the value of `debug.xf7.custom_driver` (`None` when unset).
#[must_use]
pub fn kill_switch_reason(property: Option<&str>) -> Option<&'static str> {
    (property.map(str::trim) == Some("0")).then_some(KILL_SWITCH_REASON)
}

/// Value of `debug.xf7.custom_driver`, read the way the thread bins read their property.
#[cfg(target_os = "android")]
#[must_use]
pub fn custom_driver_property() -> Option<String> {
    extern "C" {
        fn __system_property_get(
            name: *const core::ffi::c_char,
            value: *mut core::ffi::c_char,
        ) -> i32;
    }
    // `PROP_VALUE_MAX` is 92 bytes including the terminator.
    let mut value = [0u8; 92];
    // SAFETY: the name ends in NUL and `value` holds `PROP_VALUE_MAX` bytes, the most written.
    let len = unsafe {
        __system_property_get(
            c"debug.xf7.custom_driver".as_ptr(),
            value.as_mut_ptr().cast::<core::ffi::c_char>(),
        )
    };
    let len = usize::try_from(len).ok().filter(|&n| n > 0)?;
    Some(String::from_utf8_lossy(&value[..len.min(value.len())]).into_owned())
}

/// No system properties off Android: the kill switch is never set.
#[cfg(not(target_os = "android"))]
#[must_use]
pub fn custom_driver_property() -> Option<String> {
    None
}

/// Checks that `native_lib_dir` is absolute and holds every hook library as a regular file.
///
/// # Errors
/// The reason naming the first missing library.
pub fn check_hook_libraries(native_lib_dir: &Path) -> Result<(), String> {
    if !native_lib_dir.is_absolute() {
        return Err(format!(
            "native library directory \"{}\" is not an absolute path; the APK must be installed with extracted native libraries",
            native_lib_dir.display()
        ));
    }
    for name in HOOK_LIBRARIES {
        if !std::fs::metadata(native_lib_dir.join(name)).is_ok_and(|m| m.is_file()) {
            return Err(format!(
                "hook library {name} is missing from {}; the APK must be installed with extracted native libraries",
                native_lib_dir.display()
            ));
        }
    }
    Ok(())
}

/// `dir` as UTF-8 ending in exactly one `/`: libadrenotools joins it to file names by plain
/// string concatenation.
#[must_use]
pub fn dir_with_trailing_slash(dir: &Path) -> Option<String> {
    let s = dir.to_str()?;
    if s.is_empty() || s.contains('\0') {
        return None;
    }
    let mut out = s.trim_end_matches('/').to_owned();
    out.push('/');
    Some(out)
}

/// Opens the hooked loader for the driver `library_name` in `driver_dir`. The `libadrenotools.so`
/// handle and the returned loader handle are never closed: a Vulkan loader cannot be unloaded
/// once an instance used it.
///
/// # Errors
/// `LoadFailed` with the reason recorded for `last_load_error`.
#[cfg(target_os = "android")]
pub fn open_libvulkan(
    native_lib_dir: &Path,
    driver_dir: &Path,
    library_name: &str,
) -> Result<*mut core::ffi::c_void, crate::DriverError> {
    use core::ffi::{c_char, c_int, c_void};
    use std::ffi::{CStr, CString};

    use crate::{record_load_error, DriverError};

    const RTLD_LOCAL: c_int = 0;
    const RTLD_NOW: c_int = 2;
    type FnOpenLibvulkan = unsafe extern "C" fn(
        dlopen_mode: c_int,
        feature_flags: c_int,
        tmp_lib_dir: *const c_char,
        hook_lib_dir: *const c_char,
        custom_driver_dir: *const c_char,
        custom_driver_name: *const c_char,
        file_redirect_dir: *const c_char,
        user_mapping_handle: *mut *mut c_void,
    ) -> *mut c_void;
    extern "C" {
        fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlerror() -> *const c_char;
    }
    let fail = |reason: String| {
        record_load_error(reason);
        DriverError::LoadFailed
    };
    let linker_reason = || {
        // The string is owned by the linker until this thread's next dl* call.
        // SAFETY: dlerror returns null or a NUL-terminated string, copied before any other dl* call.
        unsafe {
            let message = dlerror();
            if message.is_null() {
                String::from("the linker gave no reason")
            } else {
                CStr::from_ptr(message).to_string_lossy().into_owned()
            }
        }
    };

    check_hook_libraries(native_lib_dir).map_err(fail)?;
    let as_c = |s: Option<String>| s.and_then(|s| CString::new(s).ok());
    let (Some(hook_dir), Some(custom_dir), Some(name)) = (
        as_c(dir_with_trailing_slash(native_lib_dir)),
        as_c(dir_with_trailing_slash(driver_dir)),
        as_c(Some(library_name.to_owned())),
    ) else {
        return Err(fail(format!(
            "driver library {library_name} has a directory or name that cannot be passed to libadrenotools"
        )));
    };

    // nativeLibraryDir is on the app namespace's search path, so the name is enough.
    // SAFETY: the name is a NUL-terminated literal; the flags are valid dlopen flags.
    let lib = unsafe { dlopen(c"libadrenotools.so".as_ptr(), RTLD_NOW | RTLD_LOCAL) };
    if lib.is_null() {
        return Err(fail(format!(
            "hook library libadrenotools.so could not be loaded: {}",
            linker_reason()
        )));
    }
    // SAFETY: lib is a live dlopen handle and the symbol name is NUL-terminated.
    let entry = unsafe { dlsym(lib, c"adrenotools_open_libvulkan".as_ptr()) };
    if entry.is_null() {
        return Err(fail(
            "hook library libadrenotools.so exports no adrenotools_open_libvulkan".to_owned(),
        ));
    }
    // FnOpenLibvulkan is the C signature of include/adrenotools/driver.h at the vendored pin.
    let open: FnOpenLibvulkan =
        // SAFETY: entry is libadrenotools' adrenotools_open_libvulkan, of type FnOpenLibvulkan.
        unsafe { core::mem::transmute::<*mut c_void, FnOpenLibvulkan>(entry) };
    // Null tmpLibDir (ignored on API 29+), fileRedirectDir and userMappingHandle are allowed
    // with only the custom flag set.
    // SAFETY: every string is NUL-terminated and outlives the call; the nulls are allowed.
    let handle = unsafe {
        open(
            RTLD_NOW | RTLD_LOCAL,
            ADRENOTOOLS_DRIVER_CUSTOM,
            core::ptr::null(),
            hook_dir.as_ptr(),
            custom_dir.as_ptr(),
            name.as_ptr(),
            core::ptr::null(),
            core::ptr::null_mut(),
        )
    };
    if handle.is_null() {
        return Err(fail(OPEN_FAILED_REASON.to_owned()));
    }
    // SAFETY: handle is the non-null loader handle just returned; the name is NUL-terminated.
    if unsafe { dlsym(handle, c"vkGetInstanceProcAddr".as_ptr()) }.is_null() {
        return Err(fail(
            "the hooked Vulkan loader exports no vkGetInstanceProcAddr".to_owned(),
        ));
    }
    Ok(handle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn kill_switch_reads_only_zero_as_off() {
        assert_eq!(kill_switch_reason(Some("0")), Some(KILL_SWITCH_REASON));
        assert_eq!(kill_switch_reason(Some(" 0\n")), Some(KILL_SWITCH_REASON));
        for other in [None, Some(""), Some("1"), Some("00"), Some("false")] {
            assert_eq!(kill_switch_reason(other), None, "{other:?}");
        }
    }

    #[test]
    fn directories_end_in_exactly_one_slash() {
        assert_eq!(
            dir_with_trailing_slash(Path::new("/data/app/x/lib/arm64")).as_deref(),
            Some("/data/app/x/lib/arm64/")
        );
        assert_eq!(
            dir_with_trailing_slash(Path::new("/data/user/0/p/files/drivers/turnip//")).as_deref(),
            Some("/data/user/0/p/files/drivers/turnip/")
        );
        assert_eq!(dir_with_trailing_slash(Path::new("")), None);
    }

    #[test]
    fn hook_libraries_must_all_be_present_in_an_absolute_directory() {
        let empty = check_hook_libraries(Path::new("")).unwrap_err();
        assert!(empty.contains("not an absolute path"), "{empty}");
        let relative = check_hook_libraries(Path::new("lib/arm64")).unwrap_err();
        assert!(relative.contains("not an absolute path"), "{relative}");

        let dir = std::env::temp_dir().join(format!("xf7-hooklibs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        let missing = check_hook_libraries(&dir).unwrap_err();
        assert!(
            missing.starts_with("hook library libadrenotools.so is missing from "),
            "{missing}"
        );
        assert!(missing.ends_with("the APK must be installed with extracted native libraries"));

        fs::write(dir.join("libadrenotools.so"), b"x").expect("write");
        fs::create_dir(dir.join("libmain_hook.so")).expect("a directory is not a library");
        let not_file = check_hook_libraries(&dir).unwrap_err();
        assert!(not_file.contains("libmain_hook.so"), "{not_file}");

        fs::remove_dir(dir.join("libmain_hook.so")).expect("rmdir");
        fs::write(dir.join("libmain_hook.so"), b"x").expect("write");
        assert!(check_hook_libraries(&dir)
            .unwrap_err()
            .contains("libhook_impl.so"));
        fs::write(dir.join("libhook_impl.so"), b"x").expect("write");
        assert_eq!(check_hook_libraries(&dir), Ok(()));
        let _ = fs::remove_dir_all(&dir);
    }
}
