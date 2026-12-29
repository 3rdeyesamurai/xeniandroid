// Vulkan driver probe (ADR-0013): a throw-away VkInstance created through the
// injected loader reports which driver the process really renders with. It
// never touches the presenter, the window or the emulator.

// The NDK's own headers: the host build has no upstream Vulkan-Headers path.
// GATE-C6: prototypes stay off, every entry point comes through the loader.
#define VK_NO_PROTOTYPES
#include <vulkan/vulkan.h>

#include <algorithm>
#include <cstdint>
#include <cstring>
#include <string>
#include <vector>

#include "xenia/base/logging.h"
#include "xenia_android_ffi.h"
#include "xenia_host.h"

namespace fold7 {
namespace {

std::string ResultName(VkResult result) {
  switch (result) {
    case VK_ERROR_OUT_OF_HOST_MEMORY:
      return "VK_ERROR_OUT_OF_HOST_MEMORY";
    case VK_ERROR_OUT_OF_DEVICE_MEMORY:
      return "VK_ERROR_OUT_OF_DEVICE_MEMORY";
    case VK_ERROR_INITIALIZATION_FAILED:
      return "VK_ERROR_INITIALIZATION_FAILED";
    case VK_ERROR_LAYER_NOT_PRESENT:
      return "VK_ERROR_LAYER_NOT_PRESENT";
    case VK_ERROR_EXTENSION_NOT_PRESENT:
      return "VK_ERROR_EXTENSION_NOT_PRESENT";
    case VK_ERROR_INCOMPATIBLE_DRIVER:
      return "VK_ERROR_INCOMPATIBLE_DRIVER";
    default:
      return "VkResult " + std::to_string(static_cast<int32_t>(result));
  }
}

void CopyText(char (&dst)[256], const char* src, size_t src_cap) {
  const size_t n = std::min(strnlen(src, src_cap), sizeof(dst) - 1);
  std::memcpy(dst, src, n);
  dst[n] = '\0';
}

template <typename T>
T Proc(PFN_vkGetInstanceProcAddr gipa, VkInstance instance, const char* name) {
  return reinterpret_cast<T>(gipa(instance, name));
}

// VkPhysicalDeviceDriverProperties may be chained when the device is Vulkan
// 1.2 or exposes VK_KHR_driver_properties.
bool HasDriverProperties(PFN_vkGetInstanceProcAddr gipa, VkInstance instance,
                         VkPhysicalDevice device, uint32_t api_version) {
  if (api_version >= VK_API_VERSION_1_2) {
    return true;
  }
  auto enumerate = Proc<PFN_vkEnumerateDeviceExtensionProperties>(
      gipa, instance, "vkEnumerateDeviceExtensionProperties");
  uint32_t count = 0;
  if (!enumerate || enumerate(device, nullptr, &count, nullptr) != VK_SUCCESS) {
    return false;
  }
  std::vector<VkExtensionProperties> extensions(count);
  if (enumerate(device, nullptr, &count, extensions.data()) != VK_SUCCESS) {
    return false;
  }
  return std::any_of(extensions.begin(), extensions.end(), [](const auto& e) {
    return std::strcmp(e.extensionName,
                       VK_KHR_DRIVER_PROPERTIES_EXTENSION_NAME) == 0;
  });
}

int32_t Describe(PFN_vkGetInstanceProcAddr gipa, VkInstance instance,
                 XeVulkanDriverInfo* out, std::string* error) {
  auto enumerate = Proc<PFN_vkEnumeratePhysicalDevices>(
      gipa, instance, "vkEnumeratePhysicalDevices");
  auto properties2 = Proc<PFN_vkGetPhysicalDeviceProperties2>(
      gipa, instance, "vkGetPhysicalDeviceProperties2");
  if (!enumerate || !properties2) {
    *error = "the Vulkan loader lacks vkEnumeratePhysicalDevices or "
             "vkGetPhysicalDeviceProperties2";
    return XE_STATUS_DRIVER_LOAD_FAILED;
  }
  uint32_t count = 1;
  VkPhysicalDevice device = VK_NULL_HANDLE;
  const VkResult result = enumerate(instance, &count, &device);
  if (result != VK_SUCCESS && result != VK_INCOMPLETE) {
    *error = "vkEnumeratePhysicalDevices returned " + ResultName(result);
    return XE_STATUS_DRIVER_LOAD_FAILED;
  }
  if (count == 0 || device == VK_NULL_HANDLE) {
    *error = "no Vulkan physical device";
    return XE_STATUS_DRIVER_LOAD_FAILED;
  }
  VkPhysicalDeviceProperties2 properties = {};
  properties.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROPERTIES_2;
  properties2(device, &properties);
  VkPhysicalDeviceDriverProperties driver = {};
  driver.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DRIVER_PROPERTIES;
  if (HasDriverProperties(gipa, instance, device,
                          properties.properties.apiVersion)) {
    properties.pNext = &driver;
    properties2(device, &properties);
  }
  const VkPhysicalDeviceProperties& p = properties.properties;
  out->driver_id = static_cast<uint32_t>(driver.driverID);
  out->driver_version = p.driverVersion;
  out->api_version = p.apiVersion;
  out->vendor_id = p.vendorID;
  out->device_id = p.deviceID;
  CopyText(out->driver_name, driver.driverName, VK_MAX_DRIVER_NAME_SIZE);
  CopyText(out->driver_info, driver.driverInfo, VK_MAX_DRIVER_INFO_SIZE);
  CopyText(out->device_name, p.deviceName, VK_MAX_PHYSICAL_DEVICE_NAME_SIZE);
  XELOGI("Vulkan driver probe: {} ({}), driverID {}, driver version {:08X}, "
         "device {}",
         out->driver_name, out->driver_info, out->driver_id,
         out->driver_version, out->device_name);
  return XE_STATUS_OK;
}

}  // namespace

// Fills `out` (zeroed by the caller) or sets `error`. The instance is
// destroyed on every path.
int32_t ProbeVulkanDriver(XeVulkanDriverInfo* out, std::string* error) {
  auto gipa = reinterpret_cast<PFN_vkGetInstanceProcAddr>(
      xe_vulkan_get_instance_proc_addr());
  if (!gipa) {
    *error = "no vkGetInstanceProcAddr in the Vulkan loader";
    return XE_STATUS_DRIVER_LOAD_FAILED;
  }
  auto create =
      Proc<PFN_vkCreateInstance>(gipa, VK_NULL_HANDLE, "vkCreateInstance");
  if (!create) {
    *error = "the Vulkan loader lacks vkCreateInstance";
    return XE_STATUS_DRIVER_LOAD_FAILED;
  }
  VkApplicationInfo app = {};
  app.sType = VK_STRUCTURE_TYPE_APPLICATION_INFO;
  app.pApplicationName = "xenia-fold7 driver probe";
  app.apiVersion = VK_API_VERSION_1_1;
  VkInstanceCreateInfo create_info = {};
  create_info.sType = VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO;
  create_info.pApplicationInfo = &app;
  VkInstance instance = VK_NULL_HANDLE;
  const VkResult result = create(&create_info, nullptr, &instance);
  if (result != VK_SUCCESS) {
    *error = "vkCreateInstance returned " + ResultName(result);
    return XE_STATUS_DRIVER_LOAD_FAILED;
  }
  int32_t status = XE_STATUS_DRIVER_LOAD_FAILED;
  try {
    status = Describe(gipa, instance, out, error);
  } catch (...) {
    *error = "the Vulkan driver probe failed with an exception";
  }
  if (auto destroy =
          Proc<PFN_vkDestroyInstance>(gipa, instance, "vkDestroyInstance")) {
    destroy(instance, nullptr);
  }
  return status;
}

}  // namespace fold7
