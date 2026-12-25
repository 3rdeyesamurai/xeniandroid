// Emulator host stand-in for builds without the Xenia core (XENIA_UPSTREAM_DIR
// unset). Every entry point reports XE_STATUS_CORE_NOT_LINKED so the runtime
// and the app can say so instead of pretending a title launched.

#include "xenia_android_ffi.h"
#include "xenia_host.h"

extern "C" {

int32_t xe_host_is_linked(void) { return 0; }
int32_t xe_host_start(const char*, const char*) { return XE_STATUS_CORE_NOT_LINKED; }
int32_t xe_host_set_surface(void*, uint32_t, uint32_t) { return XE_STATUS_CORE_NOT_LINKED; }
int32_t xe_host_launch(const char*, const char*) { return XE_STATUS_CORE_NOT_LINKED; }
int32_t xe_host_set_paused(uint8_t) { return XE_STATUS_CORE_NOT_LINKED; }
int32_t xe_host_stop(void) { return XE_STATUS_CORE_NOT_LINKED; }

int32_t xe_host_get_stats(XeHostStats* out_stats) {
  if (out_stats == nullptr) return XE_STATUS_INVALID_ARG;
  *out_stats = XeHostStats{};
  return XE_STATUS_CORE_NOT_LINKED;
}

size_t xe_host_last_error(char* out_utf8, size_t cap) {
  if (out_utf8 != nullptr && cap > 0) out_utf8[0] = '\0';
  return 0;
}

int32_t xe_host_probe_vulkan(XeVulkanDriverInfo* out_info) {
  if (out_info == nullptr) return XE_STATUS_INVALID_ARG;
  *out_info = XeVulkanDriverInfo{};
  return XE_STATUS_CORE_NOT_LINKED;
}

int32_t xe_host_save_pipeline_cache(uint32_t) { return XE_STATUS_CORE_NOT_LINKED; }

int32_t xe_host_ui_touch(uint32_t, uint8_t, float, float) {
  return XE_STATUS_CORE_NOT_LINKED;
}
int32_t xe_host_ui_key(uint16_t, uint8_t) { return XE_STATUS_CORE_NOT_LINKED; }
int32_t xe_host_ui_char(uint16_t) { return XE_STATUS_CORE_NOT_LINKED; }
int32_t xe_host_ui_wants_text(uint8_t* out_wants) {
  if (out_wants == nullptr) return XE_STATUS_INVALID_ARG;
  *out_wants = 0;
  return XE_STATUS_CORE_NOT_LINKED;
}

}  // extern "C"
