#![deny(unsafe_op_in_unsafe_fn)]
#![warn(clippy::all, clippy::pedantic)]

use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

#[cfg(unix)]
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
#[cfg(unix)]
use std::os::unix::fs::FileExt;

pub const STATUS_OK: i32 = 0;
pub const STATUS_INVALID_ARG: i32 = -1;
pub const STATUS_NOT_INITIALIZED: i32 = -2;
pub const STATUS_IO_ERROR: i32 = -5;
pub const STATUS_PERMISSION_DENIED: i32 = -6;

struct RegisteredFd {
    handle: u64,
    file: File,
    size_bytes: u64,
}

struct RegistryInner {
    by_uri: HashMap<String, u64>,
    by_handle: HashMap<u64, Arc<RegisteredFd>>,
}

/// Thread-safe registry of detached SAF file descriptors owned as `OwnedFd` / `File`.
pub struct SafVfsRegistry {
    next_handle: AtomicU64,
    inner: RwLock<RegistryInner>,
}

impl SafVfsRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self {
            next_handle: AtomicU64::new(1),
            inner: RwLock::new(RegistryInner {
                by_uri: HashMap::new(),
                by_handle: HashMap::new(),
            }),
        }
    }

    /// Registers a detached POSIX FD under `uri_key`, taking ownership IMMEDIATELY so that
    /// `detached_fd` is closed on ALL error paths (empty `uri_key`, lock poison, etc.).
    ///
    /// # Errors
    /// Returns negative `XeStatus` on invalid argument or poisoned lock.
    #[cfg(unix)]
    pub fn register_fd(
        &self,
        uri_key: &str,
        detached_fd: i32,
        size_bytes: u64,
    ) -> Result<u64, i32> {
        if detached_fd < 0 {
            return Err(STATUS_INVALID_ARG);
        }
        // Take ownership immediately: OwnedFd guarantees close() on every early return / error path.
        // SAFETY: Contract transfers exclusive ownership of detached_fd from JVM ParcelFileDescriptor.detachFd().
        let owned = unsafe { OwnedFd::from_raw_fd(detached_fd) };
        let file = File::from(owned);

        if uri_key.is_empty() || uri_key.contains('\0') {
            // `file` drops here, closing `detached_fd`.
            return Err(STATUS_INVALID_ARG);
        }

        let handle = self.next_handle.fetch_add(1, Ordering::Relaxed);
        let entry = Arc::new(RegisteredFd {
            handle,
            file,
            size_bytes,
        });

        let Ok(mut guard) = self.inner.write() else {
            return Err(STATUS_IO_ERROR);
        };
        if let Some(old_handle) = guard.by_uri.insert(uri_key.to_owned(), handle) {
            guard.by_handle.remove(&old_handle);
        }
        guard.by_handle.insert(handle, entry);
        Ok(handle)
    }

    /// Unregisters and closes the `OwnedFd` associated with `uri_key`.
    #[must_use]
    pub fn unregister_fd(&self, uri_key: &str) -> i32 {
        if uri_key.is_empty() {
            return STATUS_INVALID_ARG;
        }
        let Ok(mut guard) = self.inner.write() else {
            return STATUS_IO_ERROR;
        };
        let Some(handle) = guard.by_uri.remove(uri_key) else {
            return STATUS_NOT_INITIALIZED;
        };
        guard.by_handle.remove(&handle);
        STATUS_OK
    }

    /// Resolves `uri_key` to its opaque `fd_handle`.
    #[must_use]
    pub fn resolve_handle(&self, uri_key: &str) -> Option<u64> {
        let guard = self.inner.read().ok()?;
        guard.by_uri.get(uri_key).copied()
    }

    /// Returns the raw descriptor registered under `uri_key`. The registry keeps ownership:
    /// the descriptor stays open until `unregister_fd`.
    #[cfg(unix)]
    #[must_use]
    pub fn raw_fd(&self, uri_key: &str) -> Option<i32> {
        let guard = self.inner.read().ok()?;
        let handle = guard.by_uri.get(uri_key)?;
        guard.by_handle.get(handle).map(|e| e.file.as_raw_fd())
    }

    /// Duplicates the descriptor registered under `uri_key` with the standard library. The
    /// duplicate stays open after `unregister_fd` or a re-registration of the key.
    #[cfg(unix)]
    #[must_use]
    pub fn try_clone_fd(&self, uri_key: &str) -> Option<OwnedFd> {
        let guard = self.inner.read().ok()?;
        let handle = guard.by_uri.get(uri_key)?;
        let entry = guard.by_handle.get(handle)?;
        entry.file.try_clone().ok().map(OwnedFd::from)
    }

    /// Returns registered size in bytes for `fd_handle`.
    #[must_use]
    pub fn size_bytes(&self, fd_handle: u64) -> Option<u64> {
        let guard = self.inner.read().ok()?;
        guard.by_handle.get(&fd_handle).map(|e| e.size_bytes)
    }

    /// Positional thread-safe `pread` over a registered SAF FD (zero shared seek offset).
    ///
    /// # Errors
    /// Returns negative `XeStatus` on unknown handle, revoked FD, or I/O failure.
    #[cfg(unix)]
    pub fn pread(&self, fd_handle: u64, offset: u64, dst: &mut [u8]) -> Result<usize, i32> {
        let entry = {
            let Ok(guard) = self.inner.read() else {
                return Err(STATUS_IO_ERROR);
            };
            let Some(e) = guard.by_handle.get(&fd_handle) else {
                return Err(STATUS_NOT_INITIALIZED);
            };
            Arc::clone(e)
        };
        let _ = entry.handle;
        if dst.is_empty() {
            return Ok(0);
        }
        match entry.file.read_at(dst, offset) {
            Ok(n) => Ok(n),
            Err(err) => Err(map_io_error(&err)),
        }
    }
}

impl Default for SafVfsRegistry {
    fn default() -> Self {
        Self::new()
    }
}

fn map_io_error(err: &io::Error) -> i32 {
    match err.kind() {
        io::ErrorKind::PermissionDenied => STATUS_PERMISSION_DENIED,
        _ => STATUS_IO_ERROR,
    }
}

static GLOBAL_VFS: OnceLock<SafVfsRegistry> = OnceLock::new();

/// Returns the process-global `SafVfsRegistry`.
#[must_use]
pub fn global_registry() -> &'static SafVfsRegistry {
    GLOBAL_VFS.get_or_init(SafVfsRegistry::new)
}

/// Registers a detached SAF FD under `uri_key`. Takes ownership of `detached_fd` and closes it on all error paths.
#[cfg(unix)]
#[must_use]
pub fn saf_register_fd(uri_key: &str, detached_fd: i32, size_bytes: u64) -> i32 {
    match global_registry().register_fd(uri_key, detached_fd, size_bytes) {
        Ok(_) => STATUS_OK,
        Err(status) => status,
    }
}

/// Unregisters and closes the `OwnedFd` associated with `uri_key`.
#[must_use]
pub fn saf_unregister_fd(uri_key: &str) -> i32 {
    global_registry().unregister_fd(uri_key)
}

/// FFI export: positional `pread` over a registered SAF FD handle.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn xe_saf_pread(
    fd_handle: u64,
    offset: u64,
    dst: *mut u8,
    len: usize,
    out_bytes_read: *mut usize,
) -> i32 {
    if out_bytes_read.is_null() || (len > 0 && dst.is_null()) {
        return STATUS_INVALID_ARG;
    }
    #[cfg(unix)]
    {
        let slice = if len == 0 {
            &mut []
        } else {
            // SAFETY: dst is non-null and caller guarantees valid writable buffer of len bytes.
            unsafe { core::slice::from_raw_parts_mut(dst, len) }
        };
        match global_registry().pread(fd_handle, offset, slice) {
            Ok(n) => {
                // SAFETY: out_bytes_read was checked non-null.
                unsafe {
                    *out_bytes_read = n;
                }
                STATUS_OK
            }
            Err(status) => status,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (fd_handle, offset, dst, len);
        STATUS_IO_ERROR
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[cfg(unix)]
    use std::os::fd::IntoRawFd;

    #[cfg(unix)]
    fn make_temp_fd(bytes: &[u8]) -> i32 {
        let mut path = std::env::temp_dir();
        let unique = format!(
            "xf7_saf_test_{}_{}.bin",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        );
        path.push(unique);
        let mut f = File::options()
            .create(true)
            .truncate(true)
            .read(true)
            .write(true)
            .open(&path)
            .expect("create temp");
        f.write_all(bytes).expect("write");
        let _ = std::fs::remove_file(&path);
        f.into_raw_fd()
    }

    #[cfg(unix)]
    #[test]
    fn register_pread_and_unregister_roundtrip() {
        let reg = SafVfsRegistry::new();
        let payload = b"XBOX360_SAF_VFS_TEST_PAYLOAD";
        let fd = make_temp_fd(payload);
        let handle = reg
            .register_fd(
                "content://com.android.externalstorage/game.iso",
                fd,
                payload.len() as u64,
            )
            .expect("register");
        assert_eq!(reg.size_bytes(handle), Some(payload.len() as u64));
        assert_eq!(
            reg.raw_fd("content://com.android.externalstorage/game.iso"),
            Some(fd)
        );
        assert_eq!(reg.raw_fd("content://missing"), None);

        let mut buf = [0u8; 7];
        let n = reg.pread(handle, 8, &mut buf).expect("pread");
        assert_eq!(n, 7);
        assert_eq!(&buf, b"SAF_VFS");

        assert_eq!(
            reg.unregister_fd("content://com.android.externalstorage/game.iso"),
            STATUS_OK
        );
        assert_eq!(reg.pread(handle, 0, &mut buf), Err(STATUS_NOT_INITIALIZED));
    }

    #[cfg(unix)]
    #[test]
    fn register_closes_detached_fd_on_error_paths() {
        extern "C" {
            fn fcntl(fd: core::ffi::c_int, cmd: core::ffi::c_int) -> core::ffi::c_int;
        }
        const F_GETFD: core::ffi::c_int = 1;

        let reg = SafVfsRegistry::new();
        let fd = make_temp_fd(b"should_be_closed");
        // Invalid empty uri_key must return InvalidArg AND close fd.
        assert_eq!(reg.register_fd("", fd, 16), Err(STATUS_INVALID_ARG));
        // SAFETY: fcntl(fd, F_GETFD) is safe to probe whether fd was closed (returns -1 with EBADF).
        let probe = unsafe { fcntl(fd, F_GETFD) };
        assert_eq!(probe, -1, "detached_fd leaked on error path");

        // Negative fd returns InvalidArg without panicking.
        assert_eq!(
            reg.register_fd("content://valid", -1, 16),
            Err(STATUS_INVALID_ARG)
        );
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_fd_returns_io_error() {
        let mut path = std::env::temp_dir();
        path.push(format!("xf7_saf_wo_{}.bin", std::process::id()));
        let f = File::options()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&path)
            .expect("open write-only");
        let _ = std::fs::remove_file(&path);
        let fd = f.into_raw_fd();

        let reg = SafVfsRegistry::new();
        let handle = reg
            .register_fd("content://write_only", fd, 9)
            .expect("register");
        let mut buf = [0u8; 4];
        // pread on a write-only FD fails with EBADF -> STATUS_IO_ERROR, while OwnedFd drops cleanly.
        assert_eq!(reg.pread(handle, 0, &mut buf), Err(STATUS_IO_ERROR));
    }
}
