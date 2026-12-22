# FFI Contracts: Media, VFS & Input Crates

Covers: **`audio_pipeline`**, **`saf_vfs`**, **`xex_iso_reader`**, **`input_mapper`**.

---

## 1. Crate: `audio_pipeline` (AAudio Output + SPSC Ring)
- **Bridge file:** `aaudio_bridge.cpp` (< 200 LOC) owns the NDK AAudio stream (`libaaudio.so` only; no `AudioTrack`, no Oboe). It opens a stereo float stream in low-latency mode, tries exclusive sharing first and falls back to shared, and reports the result with `xe_audio_mark_rebuilt`.
- **Host side:** the audio driver class is `RustAudioDriver` in `emulator-core/src/main/cpp/host/host_audio.cc`, created by the host's `RustAudioSystem` and injected into `Emulator::Setup`. It needs no upstream patch (there is no P8; see `third_party/patches/xenia/README.md`). The driver converts each guest frame to interleaved little-endian 6-channel float, calls `xe_audio_submit_f32`, and releases the guest's audio semaphore as the stream consumes frames, so the guest follows the output clock. When the output makes no progress for 100 ms (paused, disconnected, not started) it releases frames on the guest's own period (16000/3 us) instead. One render client drives the stream; further clients get a silent paced driver, and Xbox media player (XMP) audio is discarded and paced.
- **Real-time invariants:** Callback is `[RT-SAFE]` (zero locks, zero heap allocs, zero syscalls); underrun applies a 2 ms linear fade (`FR-AUD-3`). A route change or stream error marks the engine disconnected (`xe_audio_mark_disconnected`); `xe_audio_submit_f32` then returns `XE_STATUS_AUDIO_STREAM_DISCONNECTED` and the host restarts the stream from its 500 ms tick (`FR-AUD-4`). Pausing stops the stream and resuming starts it again.
- **Downmix:** with `channels = 6` the engine downmixes 5.1 to stereo (centre and surrounds at 0.7071, LFE at 0.5, the coefficients of upstream's `apu/conversion.h`). XMA decoding is upstream FFmpeg (P11).

```rust
#[repr(C)]
pub struct XeAudioConfig {
    pub sample_rate_hz: u32,       // 48000
    pub channels: u32,             // 2 (stereo) or 6 (downmixed to 2); the host passes 6
    pub ring_capacity_frames: u32, // rounded up to a power of 2 (minimum 64); above 1 << 20 -> INVALID_ARG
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

/// [CONTROL-PLANE] Creates the engine (ring, gain, counters). The AAudio stream is started
/// separately with xe_aaudio_start(sample_rate_hz, channels) and stopped with xe_aaudio_stop().
#[no_mangle]
pub extern "C" fn xe_audio_init(cfg: *const XeAudioConfig) -> i32;

#[no_mangle]
pub extern "C" fn xe_audio_shutdown() -> i32;

/// [LOCK-FREE] [RT-SAFE] Producer push from the host's RustAudioDriver::SubmitFrame.
/// Copies frame_count * channels f32 samples into the lock-free SPSC ring without blocking.
/// Returns XE_STATUS_RING_FULL when fewer than frame_count frames were accepted.
#[no_mangle]
pub extern "C" fn xe_audio_submit_f32(
    interleaved_pcm: *const f32,
    frame_count: u32,
    out_written_frames: *mut u32,
) -> i32;

/// [LOCK-FREE] Sets master gain [0.0, 1.0] atomically.
#[no_mangle]
pub extern "C" fn xe_audio_set_volume(volume: f32) -> i32;

/// [LOCK-FREE] Snapshot of audio underrun/mode stats.
#[no_mangle]
pub extern "C" fn xe_audio_get_stats(out_stats: *mut XeAudioStats) -> i32;

/// [LOCK-FREE] Monotonic frame counters since xe_audio_init: frames accepted by
/// xe_audio_submit_f32 and frames rendered to the output stream (drives the host's pacing).
#[no_mangle]
pub extern "C" fn xe_audio_get_position(out_submitted_frames: *mut u64, out_rendered_frames: *mut u64) -> i32;

/// [RT-SAFE] Called from the AAudio data callback; fills frame_count stereo f32 frames.
pub extern "C" fn xe_audio_render_stereo_f32(out_stereo: *mut f32, frame_count: u32) -> i32;
pub extern "C" fn xe_audio_mark_disconnected() -> i32;
pub extern "C" fn xe_audio_mark_rebuilt(is_exclusive: u8, is_low_latency: u8) -> i32;
```

The audio counters in `XeAudioStats` are not written into the telemetry ring: `audio_underruns_delta` is always 0 in the records `xe_rt_on_frame_presented` produces.

---

## 2. Crate: `saf_vfs` (SAF Detached FD -> `pread`)
- **Bridge file:** `saf_fd_jni.cpp` (< 200 LOC).
- **Ownership:** Passing `detached_fd` transfers POSIX FD ownership to Rust `OwnedFd`; JVM MUST NOT close it after `detachFd()`. Zero JVM `byte[]` copies (`FR-LIB-3`).
- **Launch path:** the app registers a picked `.iso` under its document URI string with `xe_saf_register_fd`. `xe_rt_launch_title` duplicates that descriptor and hands the host `/proc/self/fd/<fd>`; the runtime keeps the duplicate open until the next launch or shutdown. Android refuses to open a storage provider's document a second time by path, so the core duplicates the descriptor instead (upstream patch P15) and never opens a SAF document by path. A loose `.xex` or a package needs its sibling files, which a descriptor cannot provide, so only `.iso` files are offered from picked folders; files in the app's own games folder are passed as real paths and need no registration.

```rust
/// [CONTROL-PLANE] Registers a detached SAF ParcelFileDescriptor under uri_key.
#[no_mangle]
pub extern "C" fn xe_saf_register_fd(uri: *const u8, uri_len: usize, detached_fd: i32, size_bytes: u64) -> i32;
/// [CONTROL-PLANE] Closes and removes the OwnedFd for uri_key.
#[no_mangle]
pub extern "C" fn xe_saf_unregister_fd(uri: *const u8, uri_len: usize) -> i32;
/// [CONTROL-PLANE] Looks up the fd_handle registered under uri_key (XE_STATUS_NOT_INITIALIZED when unknown).
#[no_mangle]
pub extern "C" fn xe_saf_resolve_handle(uri: *const u8, uri_len: usize, out_handle: *mut u64) -> i32;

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
- **Callers:** the `xe_reader_*` functions have no caller in the app or the host; the app classifies files by extension and by a four-byte magic check in Kotlin (`TitleScanner`), and the core reads the title itself.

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

## 4. Crate: `input_mapper` (Native `AInputEvent` Merger & Deadzones)
- **Bridge file:** `input_ndk_bridge.cpp` (< 200 LOC).
- **Safety:** `#![forbid(unsafe_code)]` in the crate.
- **Scope:** physical gamepads only (USB or Bluetooth), four player slots. There is no on-screen touch controller and no rumble. `AKEYCODE_BUTTON_L2` / `_R2` (104 / 105) count as full triggers when no custom mapping applies.
- **Deadzone:** the crate's default radial deadzone is 0.15; the app sets 0.06 for both sticks (`ControllerMapping.kt`) because a title applies the XInput deadzone itself and the two stack as `native + game * (1 - native)`.
- **Consumer:** the host's `AndroidInputDriver` (`host/host_input.cc`) reads `xe_input_connected_mask` and `xe_input_poll_state`. The ImGui dialogs the emulator draws over the game (message boxes, storage device selector, sign-in) are answered with the gamepad; the host forwards no touch input to them.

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

/// [LOCK-FREE] Polled by the host's input driver (zero JVM crossing).
#[no_mangle]
pub extern "C" fn xe_input_poll_state(player_idx: u32, out_state: *mut XeGamepadState) -> i32;

/// Replaces the XInput button mask an Android keycode maps to, and sets the radial deadzone (clamped to 0.0 to 0.95).
pub extern "C" fn xe_input_set_mapping(player_idx: u32, android_keycode: i32, xinput_button_mask: u32) -> i32;
pub extern "C" fn xe_input_set_deadzone(player_idx: u32, deadzone: f32) -> i32;

/// Marks a player slot connected or disconnected; disconnecting clears its state.
/// Bit i of xe_input_connected_mask() is set while player i is connected.
pub extern "C" fn xe_input_set_connected(player_idx: u32, connected: u8) -> i32;
pub extern "C" fn xe_input_connected_mask() -> u32;
```
