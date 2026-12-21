#pragma once

// Emulator host C ABI (ADR-0011).
//
// The Rust runtime (xenia-android-runtime) owns policy and calls down into this
// interface. It is implemented by host/*.cc when the patched Xenia core is
// linked (XENIA_UPSTREAM_DIR set at build time) and by host/host_stub.cc
// otherwise. Every function is callable from any thread and returns an
// XeStatus (xenia_android_ffi.h) unless stated otherwise.

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef enum XeHostState {
  XE_HOST_STATE_IDLE = 0,      // no title
  XE_HOST_STATE_BOOTING = 1,   // emulator thread is setting up or launching
  XE_HOST_STATE_RUNNING = 2,
  XE_HOST_STATE_PAUSED = 3,
  XE_HOST_STATE_STOPPING = 4,
  XE_HOST_STATE_FAILED = 5,    // last launch failed; see xe_host_last_error
} XeHostState;

typedef struct XeHostStats {
  uint64_t frame_count;  // guest swaps since launch
  uint32_t fps_milli;    // 1000 * guest frames per second, 500 ms window
  uint32_t title_id;     // 0 until the title module is loaded
  uint8_t state;         // XeHostState
  uint8_t _pad[7];
} XeHostStats;

// 1 when the Xenia core is linked into this library, else 0.
int32_t xe_host_is_linked(void);

// One-time process setup: base init, storage roots, host UI thread.
// Idempotent. Paths are NUL-terminated UTF-8 app-private directories.
int32_t xe_host_start(const char* storage_root, const char* cache_root);

// Attaches (or with NULL detaches) the ANativeWindow the presenter draws to.
// Blocks until the host UI thread has applied the change, so the caller may
// release its own reference on return. The host holds its own reference.
int32_t xe_host_set_surface(void* native_window, uint32_t width_px,
                            uint32_t height_px);

// Starts a title on the emulator thread and returns at once. host_path is a
// host file path (a /proc/self/fd/N path for SAF documents). config_toml is
// the merged cvar profile written to <storage_root>/xenia-edge.config.toml
// before the emulator is created; NULL or "" keeps the existing file.
// XE_STATUS_ALREADY_INITIALIZED when a title is running.
int32_t xe_host_launch(const char* host_path, const char* config_toml);

// Records the wanted pause state and returns at once; it never waits for the
// guest. XE_STATUS_OK when the request is accepted (state RUNNING or PAUSED,
// also while an earlier request is still being applied),
// XE_STATUS_NOT_INITIALIZED otherwise, including while the title is BOOTING.
// A host worker mutes audio output, suspends every fiber-backed guest thread at
// a safepoint and only then reports XE_HOST_STATE_PAUSED; resuming releases
// exactly the threads it suspended and reports XE_HOST_STATE_RUNNING. Guest
// time is the raw host clock, so a resumed title sees the elapsed time. A
// guest thread that never reaches a safepoint keeps the state at RUNNING.
int32_t xe_host_set_paused(uint8_t paused);

// Stops the running title. XE_STATUS_OK when it was torn down in-process,
// XE_STATUS_RESTART_REQUIRED when the process must be restarted before the
// next launch.
int32_t xe_host_stop(void);

int32_t xe_host_get_stats(XeHostStats* out_stats);

// Copies the last launch or setup error as NUL-terminated UTF-8 and returns
// the full message length in bytes (0 when there is none).
size_t xe_host_last_error(char* out_utf8, size_t cap);

#ifdef __cplusplus
}  // extern "C"
#endif
