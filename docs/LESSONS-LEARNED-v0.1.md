# Engineering Lessons Learned: v0.1 (Phase 3 audit)

Rules distilled from the Phase 3 adversarial review (Code Review, QA, AppSec) of `rc/v0.1-integration`, closed at `67fa0df`. Each lesson uses the same pattern: **Rule** (what to do), **Why** (what went wrong, with the finding ID), **In the code** (exact file, symbol, constant) and **Verification** (how to prove it again). Paths are relative to the repository root; `rust/` means `emulator-core/src/main/rust/crates/`.

Status of the evidence: everything below is verified **on a host**. Anything that needs a physical Galaxy Z Fold 7 is marked *device-unverified*.

| # | Lesson | Findings |
|---|---|---|
| 1 | [Assert FFI/ABI struct layouts at compile time, per target](#1-android-bionic-lp64-sigaction-compile-time-abi-assertions) | `CR-B1`, `CR-m3` |
| 2 | [Test lock-free rings with concurrent threads under Miri](#2-miri-concurrent-ring-testing) | `CR-M1`, `CR-M2`, `CR-M5`, `QA m-5` |
| 3 | [Load GPU drivers via sealed memfd + sphal namespace on Android 15/16](#3-android-1516-selinux-sphal--sealed-memfd-driver-loading) | `AS-1`, `CR-m2`, `CR-m7` |
| 4 | [Validate fully in memory, then extract atomically](#4-atomic-zip-extraction-and-crc-32--elf64-pre-validation) | `AS-2`, `CR-M3`, `CR-M4`, `CR-m7`, `QA M-1`, `QA M-3` |

---

## 1. Android Bionic LP64 `sigaction` compile-time ABI assertions

**Rule.** Never hand-write a C struct for a libc call from memory or from the kernel's `k_sigaction`. Model each libc's layout separately, select it with `cfg(target_os, target_pointer_width)`, and pin size and every field offset with `const _: () = assert!(...)` so a wrong layout cannot compile.

**Why.** `CR-B1` (Blocker): `exception_bridge` declared `sa_sigaction` at offset 0 and `sa_flags` at offset 8. Android Bionic LP64 (`<bits/signal_types.h>`) puts `int sa_flags` at 0 and the handler at 8; glibc LP64 differs again (`sa_mask` before `sa_flags`). Calling `sigaction()` would have passed `SA_SIGINFO | SA_ONSTACK` (`0x08000004`) as the handler address, so the first `SIGSEGV`/`SIGBUS` (every JIT and write-watch fault) would crash the process. Host tests could not catch it because the host is glibc.

**In the code** (`rust/exception_bridge/src/lib.rs`):
- `BionicLp64SigAction`: 32 bytes; `sa_flags` @ 0 (`c_int`), `sa_sigaction` @ 8, `sa_mask` @ 16 (`u64`, LP64 Bionic `sigset_t` is 8 bytes), `sa_restorer` @ 24.
- `GlibcLp64SigAction`: 152 bytes; `sa_sigaction` @ 0, `sa_mask` @ 8 (`[u64; 16]`), `sa_flags` @ 136, `sa_restorer` @ 144.
- Each type has `const _: () = assert!(size_of::<T>() == N)` and four `offset_of!` assertions; both types are compiled on every host and target so the assertions always run.
- `unix_sig::SigAction` is a type alias chosen by `#[cfg(all(target_os = "android", target_pointer_width = "64"))]` (Bionic) or `target_os = "linux"` (glibc); `make_sigaction` and `empty_sigaction` have one definition per layout. Linux/Android configurations with no matching alias (for example a 32-bit pointer width) fail to compile instead of falling back to a guess.
- Unit test `sigaction_abi_layouts_match_bionic_lp64_and_glibc_lp64` repeats the same checks at runtime.
- Companion rule (`CR-m3`): thread-local alternate stacks live in `AltStackGuard`, whose `Drop` calls `sigaltstack` with `SS_DISABLE` (`2`) before freeing the buffer, so a signal during TLS teardown cannot use freed memory.

**Verification.**
- `cargo test -p exception_bridge --locked` (3 tests) and `cargo +"$XENIA_MIRI_TOOLCHAIN" miri test -p exception_bridge` (3 tests).
- A deliberate edit to any offset must fail the **build**, not just a test.
- When adding another libc struct (`stack_t`, `siginfo_t`, `dlext`), copy the numbers from the pinned NDK r29 headers, not from glibc, and add the same assertions.
- *Device-unverified:* a real `SIGSEGV` on Snapdragon 8 Elite reaching `signal_trampoline` and resuming. Miri and host tests only exercise the glibc layout at runtime.

---

## 2. Miri concurrent ring testing

**Rule.** Every lock-free structure ships with a test that runs real concurrent threads and passes under Miri on the pinned nightly. A single-threaded Miri pass proves nothing about data races. A type that is `unsafe impl Sync` must not expose safe `&self` methods that two callers of the same role can run at once, unless the type enforces it.

**Why.**
- `CR-M1`: `TelemetryRing::latest_slot()` read a 64-byte slot with a plain read while `push()` could overwrite it (data race, torn snapshot). `AudioSpscRing`, `TelemetryRing` and `AsyncFlushQueue` were `Sync` with safe `push`/`pop`, so two producers silently broke the single-producer assumption.
- `CR-M2`: the real-time AAudio callback took an `RwLock` (priority inversion, dropouts).
- `CR-M5`: `xe_ww_destroy` freed a handle a concurrent `xe_ww_mark_dirty` (the `SIGSEGV` path) might still hold.
- `QA m-5`: CI Miri covered 4 of the 6 lock-free crates.

**In the code.**
- **Seqlock for a multi-word snapshot** (`rust/telemetry_ring/src/lib.rs`): `latest_seq: AtomicU64` and `latest_words: [AtomicU64; 8]`. The writer bumps the sequence before and after storing the eight words; readers retry on odd or changed sequences. Never read a shared slot with a plain pointer read.
- **Enforce roles instead of documenting them:** `telemetry_ring` and `pipeline_cache_store::AsyncFlushQueue` use `producer_lock` / `consumer_lock`; `audio_pipeline::AudioSpscRing` uses `producer_busy` / `consumer_busy` `AtomicBool` CAS guards, because the audio path must not block.
- **RT-safe hand-off** (`rust/audio_pipeline/src/lib.rs`): `AUDIO_ENGINE_PTR: AtomicPtr<AudioEngine>` plus `AUDIO_ACTIVE_READERS: AtomicUsize`. The reader increments `AUDIO_ACTIVE_READERS` (`SeqCst`) **before** loading the pointer; `swap_audio_engine` swaps the pointer, then spin-waits for the reader count to drain before freeing. `ring_capacity_frames` is capped at `MAX_RING_CAPACITY_FRAMES = 1 << 20`.
- **Quiescent reclamation for FFI handles** (`rust/writewatch_tracker/src/lib.rs`): `HandleSlot.active_readers`; `lookup_bitmap` increments before loading the slot pointer; `xe_ww_destroy` swaps the pointer to null (`SeqCst`) and waits for `active_readers == 0` before `Box::from_raw`. `drain_ranges` restores un-emitted dirty bits with `fetch_or` when `out_ranges` is full, so overflow never loses pages.
- **Orderings:** publish with `Release`, consume with `Acquire`; use `SeqCst` only for the reader-count / pointer-swap pairs above, where a store-load ordering is required.
- **Concurrent tests that exist (all run under Miri):**
  - `telemetry_ring`: `concurrent_push_pop_and_latest_slot_is_race_free_under_miri` (2 producers + 1 consumer/reader; asserts `timestamp_ns == frame_index * 1000`, i.e. no torn snapshot), `spsc_concurrent_miri_safe`.
  - `audio_pipeline`: `lock_free_rt_callback_and_concurrent_shutdown_is_ub_free_under_miri` (render thread + submit thread racing `xe_audio_shutdown`), `spsc_concurrent_transfer_miri_safe`, `audio_engine_rejects_excessive_ring_capacity`.
  - `writewatch_tracker`: `concurrent_mark_and_destroy_is_uaf_free_under_miri`, `drain_ranges_preserves_overflow_pages_across_calls`, `dirty_bitmap_concurrent_miri_safe`, `ffi_handle_lifecycle_miri_safe`.
  - `pipeline_cache_store`: `async_flush_queue_concurrent_mpmc_is_race_free_under_miri`, `async_queue_and_lru_index_miri_safe`.
  - `exception_bridge`: `lock_free_trampoline_dispatch_and_writewatch_routing_miri_safe`. `input_mapper`: 3 tests.
- Keep Miri-sized loops small (the tests above use 16 to 32 iterations); Miri is slow.

**Verification.**
- `ci-local.sh` GATE-C3 (`gate_miri` in `scripts/ci/ci-local.sh`) runs `cargo +"$XENIA_MIRI_TOOLCHAIN" miri test -p <crate>` for **all six**: `audio_pipeline telemetry_ring writewatch_tracker pipeline_cache_store input_mapper exception_bridge`. Add a new lock-free crate to that list in the same change that creates it.
- Recorded result at `67fa0df`: **25/25** (4 + 4 + 5 + 6 + 3 + 3). Pinned nightly: `nightly-2026-12-16` (`scripts/ci/toolchain-pins.env`).
- Limits: Miri proves absence of UB on the executed interleavings under its model, not correctness on arm64 hardware. Weak-memory behavior on real Oryon cores is *device-unverified*.

---

## 3. Android 15/16 SELinux `sphal` + sealed-`memfd` driver loading

**Rule.** Never `dlopen()` an executable you extracted into app-private storage on Android 15/16. Validate the bytes, copy them into a **sealed anonymous `memfd`**, and load that fd with `android_dlopen_ext(ANDROID_DLEXT_USE_LIBRARY_FD)` into a namespace that can reach vendor libraries. Keep the whole thing 16 KiB-page-safe and W^X-clean, and never touch `libvulkan.so`.

**Why.** `AS-1` (High): the first implementation used plain `dlopen` on a file in `filesDir/drivers/` (`app_data_file`). With `targetSdk = 36` the SELinux policy blocks executing app-data files, and the app's default linker namespace cannot resolve vendor `DT_NEEDED` entries a Turnip ICD needs. A load would fail on exactly the device we ship for. A TOCTOU gap between validation and load is a second reason to load from validated, sealed bytes. `CR-m2`: re-opening the same driver leaked a `dlopen` refcount.

**In the code** (`rust/turnip_loader/src/lib.rs`, `dlopen_turnip_library_with_dir`, Android variant; host variant uses `dlopen(RTLD_LOCAL | RTLD_NOW)`):
1. Read the `.so` and re-run `is_valid_aarch64_elf` on the bytes.
2. `memfd_create` via `syscall(279, "xenia_turnip_icd", MFD_CLOEXEC | MFD_ALLOW_SEALING)` (`SYS_MEMFD_CREATE_AARCH64 = 279`), wrapped in an `OwnedFd` so every error path closes it. Write all bytes, `lseek` to 0.
3. Seal with `F_ADD_SEALS` = `F_SEAL_WRITE | F_SEAL_SHRINK | F_SEAL_GROW | F_SEAL_SEAL` (`F_ADD_SEALS = 1033`).
4. Resolve `android_dlopen_ext`, `android_get_exported_namespace` and `android_create_namespace` with `dlsym(RTLD_DEFAULT, ...)` (no private link dependency).
5. Create namespace `xenia_turnip_ns` (`ANDROID_NAMESPACE_TYPE_ISOLATED | ANDROID_NAMESPACE_TYPE_SHARED`) with parent = the exported `sphal` namespace and search path `/vendor/lib64:/system/lib64` (plus the driver directory and `native_lib_dir`; see note below).
6. Call `android_dlopen_ext(soname, RTLD_LOCAL | RTLD_NOW, &AndroidDlextInfo{ flags: ANDROID_DLEXT_USE_LIBRARY_FD [| ANDROID_DLEXT_USE_NAMESPACE], library_fd: memfd })` (`0x10`, `0x200`). If the namespaced call fails, retry once with the sealed fd alone. Then `dlsym("vkGetInstanceProcAddr")`; if missing, `dlclose` and fail with `DriverError::LoadFailed`.
7. `AndroidDlextInfo` is a hand-written `#[repr(C)]` mirror of NDK r29 `<android/dlext.h>`; the reviewer checked it field by field. Apply lesson 1 to it (add size/offset assertions) when you next touch it.
- **C++ side** (`emulator-core/src/main/cpp/bridges/vulkan_loader_bridge.cpp`): `xe_vulkan_open_turnip_driver` swaps the new handle and cached `vkGetInstanceProcAddr` under one `std::mutex`, then always `dlclose(prev)` (even when `prev == handle`) to balance the refcount. Patch P1 skips `dlclose(loader_)` in `~VulkanInstance()` on Android because the bridge owns the handle.
- **`TU_DEBUG=sysmem`:** `apply_tu_debug_env` stores an `AtomicBool` (`TU_DEBUG_SYSMEM_ENABLED`); it does not call `setenv`/`unsetenv`, which is undefined behavior while other threads read the environment (`CR-m7`).
- **16 KiB and W^X constraints that the loader enforces or relies on:** every driver `PT_LOAD` must have `p_align` that is a multiple of `0x4000` (`REQUIRED_LOAD_ALIGN`); `PT_GNU_STACK` must not be executable; the staged `.so` is `0o500`; the project never maps `PROT_READ|PROT_WRITE|PROT_EXEC`. Use `page_size::host_page_size()`, never `4096`.
- **Linker-namespace rule:** the driver is the only thing loaded into `xenia_turnip_ns`; the app's default namespace is untouched, and Vulkan is reached only through the returned handle (`DT_NEEDED` of `libxenia_android_core.so` has no `libvulkan.so`).

**Open hardening notes (AppSec `AS-1` partial; non-blocking, do before first sideload):**
1. Check the return value of `fcntl(F_ADD_SEALS)` and return `Err(DriverError::LoadFailed)` instead of `let _ =`.
2. Drop `so_path.parent()` (a writable `app_data_file` directory) from the namespace search and permitted paths, and cache the namespace instead of creating one per call.

**Verification.**
- Host: `cargo test -p turnip_loader` (7 tests) covers everything before the `dlopen` call. `scripts/ci/check-no-libvulkan.sh` / `apk_audit.py` confirm zero `libvulkan.so` `DT_NEEDED`.
- *Device-unverified (needs sideload on Android 16 / Snapdragon 8 Elite):* that the sealed-`memfd` + `sphal` load succeeds under the device's SELinux policy, that Turnip finds its vendor dependencies, and that `vkCreateInstance` works. The namespace helpers are resolved with `dlsym` at runtime: if `android_dlopen_ext` is absent the load fails with `LoadFailed`, and if the namespace helpers are absent the namespace is skipped, so behavior on a future Android release must be re-checked on a device.

---

## 4. Atomic ZIP extraction and CRC-32 / ELF64 pre-validation

**Rule.** Treat a user-supplied archive as hostile. Parse and validate **everything in memory** (names, limits, CRC-32, ELF headers) before the first byte reaches disk; then write into a private staging directory and publish with one `rename`. Bound every read, and take ownership of the input fd on the first line.

**Why.**
- `AS-2`: duplicate members let a benign entry pass validation and a second one be extracted; no CRC check let corrupt drivers through; the ELF check looked at only 24 bytes (`CR-m7`).
- `CR-M3`: driver ID `".."` made `extract_root.join(id)` equal the parent, and `delete()` / failure cleanup called `remove_dir_all` on it.
- `CR-M4`: `read_to_end` with no cap (a multi-GiB file chosen by mistake means OOM) and an early-return path that leaked the detached fd.
- `QA M-1`: schema, manifest and Kotlin disagreed with the real ZIP on the entry library name.
- `QA M-3`: native driver state was memory-only and vanished when Android killed the process.

**In the code.**
- **Input bound and fd ownership** (`rust/xenia-android-runtime/src/lib.rs`, `xe_driver_import_zip_fd`): wraps the fd in `OwnedFd::from_raw_fd` immediately when `zip_fd >= 0`, reads through `file.take(MAX_UNCOMPRESSED_BYTES + 1)`, rejects larger input as `ZipUnsafe`. Test: `xe_driver_import_zip_fd_closes_fd_on_early_error`.
- **Limits** (`rust/turnip_loader/src/lib.rs`): `MAX_UNCOMPRESSED_BYTES = 64 * 1024 * 1024`, `MAX_ENTRY_COUNT = 32`; the running total is `checked_add`-ed per entry and decompression gets only the remaining budget (`inflate_raw(comp, remaining_budget)`, `rust/turnip_loader/src/inflate.rs`), so a zip bomb cannot expand past the cap. Only stored (0) and deflate (8) methods are accepted.
- **Name safety** (`rust/turnip_loader/src/zip_safe.rs`): `is_safe_zip_member_path` rejects empty, leading `/` or `\`, `:`, NUL and control bytes, `"`, and `.`, `..` or empty segments; `is_safe_so_basename` limits `.so` names to ASCII alphanumerics and `._-`; symlinks are rejected from the Unix mode bits (`UNIX_IFLNK`); duplicate names are rejected with a `HashSet`. Driver IDs go through `is_safe_driver_id` (max 64 chars; lowercase/digit start; no leading/trailing dot, no `..`, no separators), and `import_zip_bytes` asserts `dest_dir.parent() == Some(extract_root)`; `delete` re-checks that the directory is a direct child of the registry root before `remove_dir_all`.
- **Integrity:** `crc32_ieee` (IEEE 802.3, polynomial `0xEDB8_8320`) of each decompressed payload must equal the central-directory CRC, before any disk I/O; the local-header CRC must also match unless a data descriptor is used. This is corruption detection, not authenticity: authenticity comes from the SHA-256 pin in `driver-manifest.json`.
- **ELF64 pre-validation** (`is_valid_aarch64_elf`): length >= 64 (`ELF64_EHDR_SIZE`); magic, `ELFCLASS64`, little-endian, `EV_CURRENT`; `e_type == ET_DYN (3)`; `e_machine == EM_AARCH64 (183)`; `e_version == 1`; `e_ehsize == 64`; `e_phentsize == 56`; `e_phnum > 0`; program-header table located with `checked_mul`/`checked_add` and fully inside the file; every `PT_LOAD` segment inside the file with `p_align` a multiple of `0x4000`; `PT_GNU_STACK` not executable; at least one `PT_LOAD`.
- **Atomic publish** (`extract_driver_zip`): staging dir `.staging-<pid>-<seq>` created `0o700` next to the destination; files opened with `O_NOFOLLOW` and mode `0o600`, the `.so` then set to `0o500`; on any error the staging dir is removed; success removes the old destination and `fs::rename(staging, dest)`. Nothing partial is ever visible under the final name.
- **Registry persistence** (`DriverManager::persist_registry`, `parse_registry_text`): `.driver-registry.json` written to a temp file, `sync_all`, `rename`; on load every ID and `.so` name is revalidated, paths are rebuilt under `extract_root`, missing libraries are dropped, unknown statuses become `Unverified`. Known gap: the file read is not size-capped.
- **Manifest parity** (`QA M-1`): `contracts/driver-manifest.schema.json` (identical copy in `docs/architecture/contracts/`) pins `sha256_status` to `"pinned"` and `zip_sha256` to `^[0-9a-f]{64}$`; `DriverManifestParser` (Kotlin) enforces the same; the legacy sentinel is accepted nowhere and survives only in negative tests (`DriverManifestParserTest`, `turnip_loader` test `verified_unverified_mismatch_persistence_and_rollback`).

**Verification.**
- `cargo test -p turnip_loader --locked`: `sha256_nist_vectors`, `driver_id_traversal_rejected`, `zip_slip_symlink_duplicate_and_crc_rejected`, `elf64_full_header_16kb_align_and_nx_stack_enforced`, `excessive_entries_rejected`, `verified_unverified_mismatch_persistence_and_rollback`, `bundled_turnip_a8xx_pinned_zip_passes_full_validation` (7 tests, runs the real bundled ZIP).
- `./gradlew :app:testDebugUnitTest` (driver manifest, verifier and view-model tests).
- Schema check: validate `app/src/main/assets/drivers/driver-manifest.json` and `docs/architecture/contracts/examples/bundled-turnip-a8xx.manifest.json` against `contracts/driver-manifest.schema.json` (Draft 2020-12; the `jsonschema` package is in `tools/data-pipeline`).
- Checklist for any new archive or file importer: bounded read; fd owned on entry; limits on count and total size enforced during decompression; path and symlink checks; duplicate rejection; checksum before write; structural validation of the payload; private staging; single `rename`; cleanup on every error path; a test for each.

---

## Cross-cutting habits that paid off

- **Make the build the first test.** Compile-time assertions (lesson 1) and `cfg` selection catch ABI mistakes that no host test can.
- **One gate list, one place.** The Miri crate list (`gate_miri`) and the gate table (`ci-local.sh --list`) are the contract; update them with the code.
- **Say what is unverified.** The Verified/Unverified table in `README.md` and the *device-unverified* markers here are part of the deliverable; do not turn a host pass into a device claim.
- **Strict schemas beat sentinels.** A pending-pin placeholder (`AS-4`) became a validation bypass. Reject the placeholder in the schema and parser, and keep a negative test.
- **Fix the layer that is wrong.** `QA M-1` was a three-way mismatch (schema, Kotlin, manifest); fix all three in one change and add a test that loads the real shipped manifest.
