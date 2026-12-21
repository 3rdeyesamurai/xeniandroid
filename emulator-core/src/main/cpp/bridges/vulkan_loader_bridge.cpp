#include <cstddef>
#include <cstdint>

#include "xenia_android_ffi.h"

// GATE-C6: libvulkan.so is never a DT_NEEDED entry. The Rust runtime opens the
// selected driver, or the system loader at run time, and owns the handle that
// Patch P1 reads through xe_vulkan_get_injected_handle().
extern "C" int32_t xe_vulkan_open_turnip_driver(
    const uint8_t* driver_id_utf8, size_t driver_id_len,
    const uint8_t* native_lib_dir_utf8, size_t native_lib_dir_len,
    uint8_t enable_sysmem_fallback) {
  void* handle = nullptr;
  return xe_turnip_open_vulkan(driver_id_utf8, driver_id_len,
                               native_lib_dir_utf8, native_lib_dir_len,
                               enable_sysmem_fallback, &handle);
}
