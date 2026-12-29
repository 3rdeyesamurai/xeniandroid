#pragma once

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Unified panic-free status codes (docs/architecture/contracts/ffi/README.md).
typedef enum XeStatus {
  // Not an error: the title stopped but the process must restart before the
  // next launch.
  XE_STATUS_RESTART_REQUIRED = 1,
  XE_STATUS_OK = 0,
  XE_STATUS_INVALID_ARG = -1,
  XE_STATUS_NOT_INITIALIZED = -2,
  XE_STATUS_ALREADY_INITIALIZED = -3,
  XE_STATUS_OUT_OF_MEMORY = -4,
  XE_STATUS_IO_ERROR = -5,
  XE_STATUS_PERMISSION_DENIED = -6,
  XE_STATUS_JIT_WX_MAPPING_DENIED = -7,
  XE_STATUS_DRIVER_SHA_MISMATCH = -8,
  XE_STATUS_DRIVER_ZIP_UNSAFE = -9,
  XE_STATUS_DRIVER_ELF_INVALID = -10,
  XE_STATUS_DRIVER_LOAD_FAILED = -11,
  XE_STATUS_CACHE_CORRUPT = -12,
  XE_STATUS_CACHE_STORAGE_LOW = -13,
  XE_STATUS_RING_FULL = -14,
  XE_STATUS_RING_EMPTY = -15,
  XE_STATUS_AUDIO_STREAM_DISCONNECTED = -16,
  XE_STATUS_UNSUPPORTED_PLATFORM_API = -17,
  XE_STATUS_CORE_NOT_LINKED = -18,
  XE_STATUS_INTERNAL_ERROR = -99,
} XeStatus;

typedef struct XeFrameMetrics {
  uint64_t frame_index;
  uint64_t frame_time_ns;
  uint64_t cpu_work_ns;
  uint64_t gpu_work_ns;
  uint32_t draw_calls;
  uint32_t gmem_loads;
  uint32_t gmem_stores;
  uint32_t fbo_switches;
  uint32_t shader_compile_stalls;
  uint32_t pipeline_cache_hits;
  uint32_t pipeline_cache_lookups;
  uint64_t jit_cache_used_bytes;
  uint64_t jit_cache_cap_bytes;
} XeFrameMetrics;

typedef struct XeFramePacingTarget {
  uint32_t target_fps;
  uint32_t max_worker_threads;
  uint8_t thermal_tier;
  uint8_t hud_downsample;
  uint8_t _pad[2];
} XeFramePacingTarget;

typedef struct XeSurfaceUpdate {
  uintptr_t native_window_ptr;
  uint32_t width_px;
  uint32_t height_px;
  uint8_t posture;
  uint8_t flex_split_enabled;
  uint8_t _pad[2];
} XeSurfaceUpdate;

typedef struct XeWxMapping {
  int32_t memfd;
  int32_t _pad;
  uint8_t* rw_base;
  const uint8_t* rx_base;
  size_t size_bytes;
} XeWxMapping;

typedef struct XeDirtyRange {
  uint64_t guest_offset;
  uint64_t length_bytes;
} XeDirtyRange;

typedef int32_t (*XeCppFaultHandler)(
    int32_t sig, void* fault_addr, void* ucontext, uint8_t* is_write_out);

typedef struct XeAudioConfig {
  uint32_t sample_rate_hz;
  uint32_t channels;
  uint32_t ring_capacity_frames;
  uint32_t pump_period_num_us;
  uint32_t pump_period_den_us;
} XeAudioConfig;

typedef struct XeAudioStats {
  uint64_t underrun_count;
  uint64_t rebuild_count;
  uint8_t is_exclusive;
  uint8_t is_low_latency;
  uint8_t _pad[6];
} XeAudioStats;

typedef struct XeTitleMeta {
  uint32_t title_id;
  uint8_t format;
  uint8_t unreadable;
  uint8_t _pad[2];
  uint64_t size_bytes;
  uint8_t title_utf8[128];
  uint8_t error_utf8[128];
} XeTitleMeta;

typedef struct XeRawMotionAxes {
  int32_t device_id;
  float left_x;
  float left_y;
  float right_x;
  float right_y;
  float ltrigger;
  float rtrigger;
  float brake;
  float gas;
  float hat_x;
  float hat_y;
} XeRawMotionAxes;

typedef struct XeGamepadState {
  uint32_t buttons_mask;
  uint8_t left_trigger;
  uint8_t right_trigger;
  uint8_t _pad[2];
  int16_t thumb_lx;
  int16_t thumb_ly;
  int16_t thumb_rx;
  int16_t thumb_ry;
} XeGamepadState;

// Core runtime & lifecycle
const char* xe_hello_from_rust(void);
int32_t xe_rt_init(const uint8_t* app_dir, size_t app_dir_len,
                   const uint8_t* cache_dir, size_t cache_dir_len,
                   const uint8_t* driver_id, size_t driver_id_len,
                   uint8_t tu_debug_sysmem);
int32_t xe_rt_shutdown(void);
int32_t xe_rt_launch_title(const uint8_t* uri, size_t uri_len,
                           const uint8_t* override_toml, size_t override_len);
int32_t xe_rt_stop_title(void);
int32_t xe_rt_set_paused(uint8_t paused);
// (linked ? 0x100 : 0) | XeHostState (xenia_host.h); never negative.
int32_t xe_rt_core_status(void);
// Copies the most recent launch or setup failure as NUL-terminated printable
// ASCII (other bytes become '?') and returns its full length; 0 when none.
size_t xe_rt_last_error(char* out_ascii, size_t cap);
int32_t xe_rt_update_surface(const XeSurfaceUpdate* update);
int32_t xe_rt_set_thermal_mode(uint8_t enabled);
// Sustained 30: lowest frame cap the governor may return. 0 = off.
int32_t xe_rt_set_fps_floor(uint32_t fps_floor);
// Creates a throw-away VkInstance through xe_vulkan_get_injected_handle() and reports the driver as JSON.
int32_t xe_rt_probe_vulkan_driver(uint8_t* out_json_buf, size_t buf_cap,
                                  size_t* out_len);
int32_t xe_rt_export_diagnostic_zip(const uint8_t* path, size_t path_len);
int32_t xe_rt_on_frame_presented(const XeFrameMetrics* metrics,
                                 XeFramePacingTarget* out_target);
// Sorts the emulator's threads into their core bins; call on the host tick.
void xe_rt_apply_thread_bins(void);

// Page size, memfd, exception bridge & writewatch
size_t xe_page_size_bytes(void);
size_t xe_page_align_up(size_t value);
int32_t xe_mem_create_guest_memfd(uint64_t size_bytes, int32_t* out_fd);
int32_t xe_mem_map_wx_jit(size_t size_bytes, uintptr_t preferred_rx_addr,
                          XeWxMapping* out_mapping, int32_t* out_errno);
int32_t xe_mem_unmap_wx_jit(XeWxMapping* mapping);
int32_t xe_exc_install_thread_altstack(void);
int32_t xe_exc_install_trampoline(uintptr_t guest_base, size_t guest_len,
                                  XeCppFaultHandler cpp_handler);
int32_t xe_exc_bind_writewatch(size_t writewatch_handle);
int32_t xe_exc_uninstall_trampoline(void);
int32_t xe_ww_create(uint64_t region_bytes, size_t* out_handle);
int32_t xe_ww_destroy(size_t handle);
int32_t xe_ww_mark_dirty(size_t handle, uint64_t guest_offset);
int32_t xe_ww_drain_ranges(size_t handle, XeDirtyRange* out_ranges,
                           size_t max_ranges, size_t* out_count);

// SAF VFS & XEX/ISO reader
int32_t xe_saf_register_fd(const uint8_t* uri, size_t uri_len,
                           int32_t detached_fd, uint64_t size_bytes);
int32_t xe_saf_unregister_fd(const uint8_t* uri, size_t uri_len);
int32_t xe_saf_resolve_handle(const uint8_t* uri, size_t uri_len,
                              uint64_t* out_handle);
int32_t xe_saf_pread(uint64_t fd_handle, uint64_t offset, uint8_t* dst,
                     size_t len, size_t* out_bytes_read);
int32_t xe_reader_probe(uint64_t fd_handle, XeTitleMeta* out_meta);
int32_t xe_reader_open(uint64_t fd_handle, size_t prefetch_bytes,
                       size_t* out_reader_handle);
int32_t xe_reader_read_at(size_t reader_handle, uint64_t offset, uint8_t* dst,
                          size_t len, size_t* out_bytes_read);
int32_t xe_reader_close(size_t reader_handle);

// Turnip driver manager & Vulkan loader (zero libvulkan.so DT_NEEDED)
int32_t xe_driver_list(uint8_t* out_json_buf, size_t buf_cap, size_t* out_len);
// A user package: xe_driver_import_zip_fd_pinned with pinned 0.
int32_t xe_driver_import_zip_fd(int32_t zip_fd,
                                const uint8_t* expected_sha256_utf8,
                                size_t expected_sha256_len,
                                const uint8_t* extract_root_utf8,
                                size_t extract_root_len, uint8_t* out_json_buf,
                                size_t buf_cap, size_t* out_len);
// pinned != 0 only for the APK's bundled package with the SHA-256 its asset
// manifest pins; only such a driver is "verified". Any other package is
// "unverified"; a typed SHA-256 only refuses a mismatch. An import never
// changes the active driver.
int32_t xe_driver_import_zip_fd_pinned(int32_t zip_fd,
                                       const uint8_t* expected_sha256_utf8,
                                       size_t expected_sha256_len,
                                       const uint8_t* extract_root_utf8,
                                       size_t extract_root_len, uint8_t pinned,
                                       uint8_t* out_json_buf, size_t buf_cap,
                                       size_t* out_len);
int32_t xe_driver_select(const uint8_t* driver_id_utf8, size_t driver_id_len);
int32_t xe_driver_delete(const uint8_t* driver_id_utf8, size_t driver_id_len);
int32_t xe_turnip_open_vulkan(const uint8_t* driver_id_utf8,
                              size_t driver_id_len,
                              const uint8_t* native_lib_dir_utf8,
                              size_t native_lib_dir_len,
                              uint8_t enable_sysmem_fallback,
                              void** out_dlopen_handle);
void* xe_vulkan_get_injected_handle(void);
// 1 when that handle is a selected custom driver, 0 when it is the system loader.
uint8_t xe_vulkan_custom_driver_active(void);
void* xe_vulkan_get_instance_proc_addr(void);

// Audio, input, ADPF & telemetry
int32_t xe_audio_init(const XeAudioConfig* cfg);
int32_t xe_audio_shutdown(void);
int32_t xe_audio_submit_f32(const float* interleaved_pcm, uint32_t frame_count,
                            uint32_t* out_written_frames);
int32_t xe_audio_render_stereo_f32(float* out_stereo, uint32_t frame_count);
int32_t xe_audio_mark_disconnected(void);
int32_t xe_audio_mark_rebuilt(uint8_t is_exclusive, uint8_t is_low_latency);
int32_t xe_audio_set_volume(float volume);
int32_t xe_audio_get_stats(XeAudioStats* out_stats);
// Monotonic frame counters since xe_audio_init: frames accepted by
// xe_audio_submit_f32 and frames rendered to the output stream.
int32_t xe_audio_get_position(uint64_t* out_submitted_frames,
                              uint64_t* out_rendered_frames);
int32_t xe_aaudio_start(uint32_t sample_rate_hz, uint32_t channels);
int32_t xe_aaudio_stop(void);

int32_t xe_input_push_motion(uint32_t player_idx, const XeRawMotionAxes* raw);
int32_t xe_input_push_key(uint32_t player_idx, int32_t key_code,
                          uint8_t pressed);
int32_t xe_input_set_mapping(uint32_t player_idx, int32_t android_keycode,
                             uint32_t xinput_button_mask);
int32_t xe_input_set_deadzone(uint32_t player_idx, float deadzone);
int32_t xe_input_poll_state(uint32_t player_idx, XeGamepadState* out_state);
// Marks a player slot connected or disconnected; disconnecting clears its
// state. Bit i of the mask is set while player i is connected.
int32_t xe_input_set_connected(uint32_t player_idx, uint8_t connected);
uint32_t xe_input_connected_mask(void);

int32_t xe_adpf_init(uint32_t target_fps, uint8_t thermal_mode_enabled);
int32_t xe_adpf_set_thermal_mode(uint8_t enabled);
int32_t xe_adpf_report_thermal_headroom(float headroom);
int32_t xe_adpf_set_degraded(uint8_t degraded);
int32_t xe_adpf_step(uint64_t actual_work_ns, uint64_t now_monotonic_ns,
                     XeFramePacingTarget* out_target);
int32_t xe_adpf_shutdown(void);
int32_t xe_adpf_ndk_start(const int32_t* thread_ids, size_t thread_count,
                          int64_t target_work_ns);
int32_t xe_adpf_ndk_poll_headroom(float* out_headroom);
int32_t xe_adpf_ndk_report_work(int64_t actual_work_ns);
void xe_adpf_ndk_stop(void);

size_t xe_telemetry_header_size(void);
size_t xe_telemetry_slot_size(void);
int32_t xe_tel_push_record(const uint8_t* record_64b);
int32_t xe_tel_snapshot_hud(uint8_t* out_json_buf, size_t buf_cap,
                            size_t* out_len);
int32_t xe_tel_export(const uint8_t* out_path, size_t path_len, uint8_t format);

int32_t xe_rt_flush_pgo_profile(const uint8_t* profraw_path_utf8,
                                size_t path_len);

// Guest-dialog input forwarded to the host UI thread. action: 0 down, 1 up,
// 2 cancel, 3 move. Coordinates are pixels in the attached game surface.
int32_t xe_rt_ui_touch(uint32_t pointer_id, uint8_t action, float x, float y);
int32_t xe_rt_ui_key(uint16_t virtual_key, uint8_t down);
int32_t xe_rt_ui_char(uint16_t utf16);
int32_t xe_rt_ui_wants_text(uint8_t* out_wants);

#ifdef __cplusplus
}
#endif
