#include <dlfcn.h>

#include <atomic>
#include <cstdint>
#include <mutex>

#include "xenia_android_ffi.h"

namespace {

std::mutex g_vk_mutex;
std::atomic<void*> g_turnip_handle{nullptr};
std::atomic<void*> g_vk_get_instance_proc_addr{nullptr};

}  // namespace

// GATE-C6: Zero DT_NEEDED on libvulkan.so; opens Turnip ICD exclusively via
// turnip_loader (Android sphal namespace + sealed memfd / host RTLD_LOCAL)
// and caches vkGetInstanceProcAddr for Patch P1.
extern "C" int32_t xe_vulkan_open_turnip_driver(
    const uint8_t* driver_id_utf8, size_t driver_id_len,
    const uint8_t* native_lib_dir_utf8, size_t native_lib_dir_len,
    uint8_t enable_sysmem_fallback) {
  void* handle = nullptr;
  const int32_t rc = xe_turnip_open_vulkan(
      driver_id_utf8, driver_id_len, native_lib_dir_utf8, native_lib_dir_len,
      enable_sysmem_fallback, &handle);
  if (rc != XE_STATUS_OK || !handle) {
    return rc == XE_STATUS_OK ? XE_STATUS_DRIVER_LOAD_FAILED : rc;
  }
  void* proc = dlsym(handle, "vkGetInstanceProcAddr");
  if (!proc) {
    dlclose(handle);
    return XE_STATUS_DRIVER_LOAD_FAILED;
  }
  void* prev = nullptr;
  {
    std::lock_guard<std::mutex> lock(g_vk_mutex);
    prev = g_turnip_handle.exchange(handle, std::memory_order_acq_rel);
    g_vk_get_instance_proc_addr.store(proc, std::memory_order_release);
  }
  // Always balance dlopen/android_dlopen_ext refcount on prev (even if prev == handle, CR-m2).
  if (prev) {
    dlclose(prev);
  }
  return XE_STATUS_OK;
}

extern "C" void* xe_vulkan_get_injected_handle(void) {
  return g_turnip_handle.load(std::memory_order_acquire);
}

extern "C" void* xe_vulkan_get_instance_proc_addr(void) {
  return g_vk_get_instance_proc_addr.load(std::memory_order_acquire);
}
