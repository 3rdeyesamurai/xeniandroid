# ADR-0008: SAF VFS & Zero-Copy XEX/ISO/GOD Streaming

- **Status:** Proposed (Gate 2)
- **Date:** 2026-12-20
- **Inputs:** `PRD.md` v0.1 (`FR-LIB-1..6`, `US-LIB-2`)

## Context
Xbox 360 retail images (ISO, GOD, XEX) are up to 7–8 GiB. Android enforces scoped storage; requesting `MANAGE_EXTERNAL_STORAGE` is forbidden (`FR-LIB-5`). Reading game data via JVM `InputStream` / `byte[]` copies over JNI causes GC stalls and double-buffering overhead.

## Decision
1. **Persistable SAF Tree Permissions (`:app`):** User selects one or more folders via `ACTION_OPEN_DOCUMENT_TREE`; `:app` calls `takePersistableUriPermission(FLAG_GRANT_READ_URI_PERMISSION)` so access survives reboot (`FR-LIB-1`).
2. **Detached File Descriptors (`saf_fd_jni.cpp` + `saf_vfs`):** For each opened game file, Kotlin calls `ContentResolver.openFileDescriptor(uri, "r").detachFd()` and passes the raw integer FD + metadata to Rust `saf_vfs` (taking ownership via `OwnedFd`). Zero JVM `byte[]` buffers ever touch game data.
3. **Zero-Copy `pread` & Read-Ahead Ring (`xex_iso_reader`):**
   - `xex_iso_reader` (`#![forbid(unsafe_code)]` using `saf_vfs`'s safe `read_exact_at` wrapper) parses ISO/XGD, GOD container headers, and XEX headers directly via offset-based `pread` (thread-safe, no shared seek cursor).
   - A configurable read-ahead prefetch ring (default 8 MiB, 256 KiB chunks, background low-priority worker) streams sequential sectors to hide flash latency on open-world titles and reports read-stall counters to `telemetry_ring`.
4. **Resilient Scanning (`FR-LIB-6`):** Truncated, corrupt, or unsupported files return typed `VfsError` variants per entry without aborting the library scan.

## Consequences
- **Positive:** Zero JNI byte-array copies; full scoped-storage compliance; thread-safe concurrent reads via `pread`.
- **Negative:** SAF tree directory enumeration on folders with thousands of files can be slower than raw POSIX `readdir`; mitigated by caching scanned title metadata (Title ID, name, format, size, mtime) in app-private storage and revalidating incrementally.

## Verification
- Host unit tests with synthetic ISO/GOD/XEX fixtures (including truncated/corrupt cases) and a test asserting zero JVM `byte[]` per-read paths; `check-no-internet-perm.sh` verifies absence of `MANAGE_EXTERNAL_STORAGE`.
