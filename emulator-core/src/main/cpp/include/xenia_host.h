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
// XE_STATUS_ALREADY_INITIALIZED when a title is running or
// xe_host_probe_vulkan is in progress.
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

// Layout is fixed (792 bytes, alignment 4); Rust mirrors it in host.rs.
typedef struct XeVulkanDriverInfo {
  uint32_t driver_id;       // VkDriverId, 0 when the driver reports none
  uint32_t driver_version;
  uint32_t api_version;
  uint32_t vendor_id;
  uint32_t device_id;
  uint8_t custom_loader;    // filled by the runtime, not the host
  uint8_t _pad[3];
  char driver_name[256];    // VK_MAX_DRIVER_NAME_SIZE, NUL-terminated
  char driver_info[256];    // VK_MAX_DRIVER_INFO_SIZE, NUL-terminated
  char device_name[256];    // VK_MAX_PHYSICAL_DEVICE_NAME_SIZE, NUL-terminated
} XeVulkanDriverInfo;

// Creates a throw-away VkInstance (API 1.1, no layers or extensions) through
// xe_vulkan_get_instance_proc_addr() and reports the first physical device's
// driver. XE_STATUS_ALREADY_INITIALIZED unless the state is IDLE or FAILED
// and no guest has started in this process, or while another probe runs;
// XE_STATUS_DRIVER_LOAD_FAILED (reason in xe_host_last_error) when no loader,
// vkCreateInstance fails or there is no physical device.
int32_t xe_host_probe_vulkan(XeVulkanDriverInfo* out_info);

// Saves the driver pipeline cache on the host cache worker thread. Not from
// the UI thread. timeout_ms == 0 queues and returns XE_STATUS_OK (a queued or
// running save absorbs it); otherwise waits at most timeout_ms: XE_STATUS_OK
// when the save succeeded, XE_STATUS_IO_ERROR when it failed or timed out.
// XE_STATUS_NOT_INITIALIZED without a live graphics system; a title that
// ended by itself keeps it. A save still running when the wait ends delays
// only the destruction of the graphics system, never the presenter, the pause
// sweep or xe_host_set_surface. Never changes xe_host_last_error.
int32_t xe_host_save_pipeline_cache(uint32_t timeout_ms);

// Guest-dialog input. Any thread. The host UI thread delivers the event to
// the window; ImGui receives it only while a dialog is open. action: 0 down,
// 1 up, 2 cancel, 3 move. x/y are pixels in the attached surface.
int32_t xe_host_ui_touch(uint32_t pointer_id, uint8_t action, float x, float y);
// virtual_key is a Windows/Xenia VirtualKey code (Backspace 0x08, Enter 0x0D).
int32_t xe_host_ui_key(uint16_t virtual_key, uint8_t down);
// One UTF-16 code unit, matching ImGuiDrawer::OnKeyChar.
int32_t xe_host_ui_char(uint16_t utf16);
// Writes 1 when a dialog has an ImGui text field focused, else 0.
int32_t xe_host_ui_wants_text(uint8_t* out_wants);

#ifdef __cplusplus
}  // extern "C"
#endif
