# FFI Contracts: Media, VFS & Input Crates

Covers: **`audio_pipeline`**, **`saf_vfs`**, **`xex_iso_reader`**, **`input_mapper`**.

---

## 1. Crate: `audio_pipeline` (Exclusive LowLatency AAudio/Oboe + SPSC Ring)
- **Bridge file:** `xenia_audio_bridge.cpp` (< 200 LOC, Patch P8: `--apu=android`).
- **Real-time invariants:** Callback is `[RT-SAFE]` (zero locks, zero heap allocs, zero syscalls); underrun applies a 2 ms linear fade (`FR-AUD-3`); BT/wired route change triggers async stream rebuild on pump thread (`FR-AUD-4`).

```rust
#[repr(C)]
pub struct XeAudioConfig {
    pub sample_rate_hz: u32,       // 48000
    pub channels: u32,             // 2 (stereo) or 6 (downmixed to 2)
    pub ring_capacity_frames: u32, // power of 2, e.g. 4096
    pub pump_period_num_us: u32,   // 16000
    pub pump_period_den_us: u32,   // 3  (16000/3 us XMA2 cadence)
}

#[repr(C)]
pub struct XeAudioStats {
    pub underrun_count: u64,
    pub rebuild_count: u64,
    pub is_exclusive: u8,
    pub is_low_latency: u8,
    pub _pad: [u8; 6],
}

/// [CONTROL-PLANE] Starts Oboe/AAudio Exclusive LowLatency stream & XMA2 pump thread.
#[no_mangle]
pub extern "C" fn xe_audio_init(cfg: *const XeAudioConfig) -> i32;

#[no_mangle]
pub extern "C" fn xe_audio_shutdown() -> i32;

/// [LOCK-FREE] [RT-SAFE] Producer push from Xenia XMA2 SubmitFrame(float*).
/// Copies frame_count * channels f32 samples into lock-free SPSC ring without blocking.
#[no_mangle]
pub extern "C" fn xe_audio_submit_f32(
    interleaved_pcm: *const f32,
    frame_count: u32,
    out_written_frames: *mut u32,
) -> i32;

/// [LOCK-FREE] Sets master gain [0.0, 1.0] atomically.
#[no_mangle]
pub extern "C" fn xe_audio_set_volume(volume: f32) -> i32;

/// [LOCK-FREE] Snapshot of audio underrun/mode stats for telemetry_ring & HUD.
#[no_mangle]
pub extern "C" fn xe_audio_get_stats(out_stats: *mut XeAudioStats) -> i32;
```

---

## 2. Crate: `saf_vfs` (SAF Detached FD -> `pread` & `memfd`)
- **Bridge file:** `saf_fd_jni.cpp` (< 200 LOC, shared with `xex_iso_reader`).
- **Ownership:** Passing `detached_fd` transfers POSIX FD ownership to Rust `OwnedFd`; JVM MUST NOT close it after `detachFd()`. Zero JVM `byte[]` copies (`FR-LIB-3`).

```rust
#[cxx::bridge(namespace = "xe::android::vfs")]
mod ffi {
    extern "Rust" {
        /// [CONTROL-PLANE] Registers a detached SAF ParcelFileDescriptor under uri_key.
        fn saf_register_fd(uri_key: &str, detached_fd: i32, size_bytes: u64) -> i32;
        /// [CONTROL-PLANE] Closes and removes the OwnedFd for uri_key.
        fn saf_unregister_fd(uri_key: &str) -> i32;
    }
}

/// [LOCK-FREE] Thread-safe positional pread over registered SAF FD (no shared seek offset).
#[no_mangle]
pub extern "C" fn xe_saf_pread(
    fd_handle: u64,
    offset: u64,
    dst: *mut u8,
    len: usize,
    out_bytes_read: *mut usize,
) -> i32;
```

---

## 3. Crate: `xex_iso_reader` (Zero-Copy Prefetch Ring for ISO/GOD/XEX)
- **Safety:** `#[forbid(unsafe_code)]` internally (delegates `pread` to `saf_vfs`).

```rust
#[repr(C)]
pub struct XeTitleMeta {
    pub title_id: u32,
    pub format: u8,          // 0 = Unknown, 1 = ISO, 2 = GOD, 3 = XEX
    pub unreadable: u8,      // 1 if truncated/corrupt (FR-LIB-6)
    pub _pad: [u8; 2],
    pub size_bytes: u64,
    pub title_utf8: [u8; 128],
    pub error_utf8: [u8; 128],
}

/// [CONTROL-PLANE] Probes ISO/GOD/XEX header via saf_vfs without full-file copy.
#[no_mangle]
pub extern "C" fn xe_reader_probe(fd_handle: u64, out_meta: *mut XeTitleMeta) -> i32;

/// [CONTROL-PLANE] Opens read-ahead prefetch ring (default 8 MiB, 256 KiB chunks).
#[no_mangle]
pub extern "C" fn xe_reader_open(
    fd_handle: u64,
    prefetch_bytes: usize,
    out_reader_handle: *mut usize,
) -> i32;

/// [LOCK-FREE] Reads from prefetch ring (falling back to saf_vfs::pread on miss & incrementing read_stalls).
#[no_mangle]
pub extern "C" fn xe_reader_read_at(
    reader_handle: usize,
    offset: u64,
    dst: *mut u8,
    len: usize,
    out_bytes_read: *mut usize,
) -> i32;

#[no_mangle]
pub extern "C" fn xe_reader_close(reader_handle: usize) -> i32;
```

---

## 4. Crate: `input_mapper` (Native `AInputEvent` Merger, Deadzones & Haptics)
- **Bridge file:** `input_ndk_bridge.cpp` (< 200 LOC).
- **Safety:** `#[forbid(unsafe_code)]` in core state/curve logic.

```rust
#[repr(C)]
pub struct XeRawMotionAxes {
    pub device_id: i32,
    pub left_x: f32,
    pub left_y: f32,
    pub right_x: f32,
    pub right_y: f32,
    pub ltrigger: f32, // AXIS_LTRIGGER
    pub rtrigger: f32, // AXIS_RTRIGGER
    pub brake: f32,    // AXIS_BRAKE (merged with LTRIGGER)
    pub gas: f32,      // AXIS_GAS   (merged with RTRIGGER)
    pub hat_x: f32,
    pub hat_y: f32,
}

#[repr(C)]
pub struct XeGamepadState {
    pub buttons_mask: u32, // XInput bitmask
    pub left_trigger: u8,  // 0..255
    pub right_trigger: u8, // 0..255
    pub _pad: [u8; 2],
    pub thumb_lx: i16,
    pub thumb_ly: i16,
    pub thumb_rx: i16,
    pub thumb_ry: i16,
}

/// [LOCK-FREE] Ingests raw AInputEvent axes, merges TRIGGER+BRAKE/GAS, applies radial deadzone.
#[no_mangle]
pub extern "C" fn xe_input_push_motion(player_idx: u32, raw: *const XeRawMotionAxes) -> i32;

/// [LOCK-FREE] Ingests Android keycode press/release mapped to XInput button.
#[no_mangle]
pub extern "C" fn xe_input_push_key(player_idx: u32, key_code: i32, pressed: u8) -> i32;

/// [LOCK-FREE] Polled by Xenia HID thread (zero JVM crossing).
#[no_mangle]
pub extern "C" fn xe_input_poll_state(player_idx: u32, out_state: *mut XeGamepadState) -> i32;
```
