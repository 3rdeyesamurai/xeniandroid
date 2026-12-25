#include <jni.h>
#include <unistd.h>

#include <cstdint>
#include <string>
#include <vector>

#include "jni_utf8.h"
#include "xenia_android_ffi.h"

extern "C" int32_t xe_vulkan_open_turnip_driver(
    const uint8_t* driver_id_utf8, size_t driver_id_len,
    const uint8_t* native_lib_dir_utf8, size_t native_lib_dir_len,
    uint8_t enable_sysmem_fallback);

namespace {

constexpr size_t kMaxDriverJsonBytes = 1024 * 1024;
// Fits the probe JSON unless its three 256-byte strings need heavy escaping.
constexpr size_t kProbeJsonBytes = 2048;

using fold7_jni::JStringToUtf8;
using fold7_jni::Utf8ToJString;

}  // namespace

extern "C" JNIEXPORT jstring JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeDriverList(
    JNIEnv* env, jclass /*clazz*/) {
  std::vector<uint8_t> buf(16384);
  size_t out_len = 0;
  int32_t rc = xe_driver_list(buf.data(), buf.size(), &out_len);
  if (rc == XE_STATUS_OUT_OF_MEMORY && out_len > buf.size() &&
      out_len <= kMaxDriverJsonBytes) {
    buf.resize(out_len);
    rc = xe_driver_list(buf.data(), buf.size(), &out_len);
  }
  if (rc != XE_STATUS_OK) {
    return Utf8ToJString(env, "[]");
  }
  std::string json(reinterpret_cast<const char*>(buf.data()), out_len);
  return Utf8ToJString(env, json);
}

namespace {

jstring ImportZip(JNIEnv* env, jint zip_fd, jstring expected_sha256,
                  jstring extract_root, bool pinned) {
  const std::string sha = JStringToUtf8(env, expected_sha256);
  const std::string root = JStringToUtf8(env, extract_root);
  std::vector<uint8_t> buf(8192);
  size_t out_len = 0;
  // The import owns and closes its fd, so a retry needs its own copy. Importing
  // the same package again is idempotent.
  const int retry_fd = zip_fd >= 0 ? dup(zip_fd) : -1;
  const auto import = [&](int fd) {
    return xe_driver_import_zip_fd_pinned(
        static_cast<int32_t>(fd), reinterpret_cast<const uint8_t*>(sha.data()),
        sha.size(), reinterpret_cast<const uint8_t*>(root.data()), root.size(),
        pinned ? 1 : 0, buf.data(), buf.size(), &out_len);
  };
  int32_t rc = import(zip_fd);
  if (rc == XE_STATUS_OUT_OF_MEMORY && out_len > buf.size() &&
      out_len <= kMaxDriverJsonBytes && retry_fd >= 0 &&
      lseek(retry_fd, 0, SEEK_SET) == 0) {
    buf.resize(out_len);
    rc = import(retry_fd);
  } else if (retry_fd >= 0) {
    close(retry_fd);
  }
  if (rc == XE_STATUS_OK && out_len > buf.size()) {
    rc = XE_STATUS_INTERNAL_ERROR;
  }
  if (rc != XE_STATUS_OK) {
    const std::string err =
        std::string("{\"error_code\":") + std::to_string(rc) + "}";
    return Utf8ToJString(env, err);
  }
  std::string json(reinterpret_cast<const char*>(buf.data()), out_len);
  return Utf8ToJString(env, json);
}

}  // namespace

extern "C" JNIEXPORT jstring JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeDriverImportZip(
    JNIEnv* env, jclass /*clazz*/, jint zip_fd, jstring expected_sha256,
    jstring extract_root) {
  return ImportZip(env, zip_fd, expected_sha256, extract_root, false);
}

extern "C" JNIEXPORT jstring JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeDriverImportZipPinned(
    JNIEnv* env, jclass /*clazz*/, jint zip_fd, jstring expected_sha256,
    jstring extract_root, jboolean pinned) {
  return ImportZip(env, zip_fd, expected_sha256, extract_root,
                   pinned == JNI_TRUE);
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeDriverSelect(
    JNIEnv* env, jclass /*clazz*/, jstring driver_id) {
  const std::string id = JStringToUtf8(env, driver_id);
  return xe_driver_select(reinterpret_cast<const uint8_t*>(id.data()),
                          id.size());
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeDriverDelete(
    JNIEnv* env, jclass /*clazz*/, jstring driver_id) {
  const std::string id = JStringToUtf8(env, driver_id);
  return xe_driver_delete(reinterpret_cast<const uint8_t*>(id.data()),
                          id.size());
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeOpenVulkanDriver(
    JNIEnv* env, jclass /*clazz*/, jstring driver_id, jstring native_lib_dir,
    jboolean enable_sysmem_fallback) {
  const std::string id = JStringToUtf8(env, driver_id);
  const std::string lib_dir = JStringToUtf8(env, native_lib_dir);
  return xe_vulkan_open_turnip_driver(
      reinterpret_cast<const uint8_t*>(id.data()), id.size(),
      reinterpret_cast<const uint8_t*>(lib_dir.data()), lib_dir.size(),
      enable_sysmem_fallback ? 1 : 0);
}

extern "C" JNIEXPORT jstring JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeVulkanProbeDriver(
    JNIEnv* env, jclass /*clazz*/) {
  std::vector<uint8_t> buf(kProbeJsonBytes);
  size_t out_len = 0;
  int32_t rc = xe_rt_probe_vulkan_driver(buf.data(), buf.size(), &out_len);
  if (rc == XE_STATUS_OUT_OF_MEMORY && out_len > buf.size() &&
      out_len <= kMaxDriverJsonBytes) {
    buf.resize(out_len);
    rc = xe_rt_probe_vulkan_driver(buf.data(), buf.size(), &out_len);
  }
  const bool written = rc != XE_STATUS_OUT_OF_MEMORY && out_len > 0 &&
                       out_len <= buf.size() && buf[out_len - 1] == '}';
  std::string json =
      written ? std::string(reinterpret_cast<const char*>(buf.data()), out_len)
              : std::string("{}");
  if (rc != XE_STATUS_OK) {
    json.pop_back();
    json += std::string(written ? "," : "") + "\"error_code\":" +
            std::to_string(rc) + "}";
  }
  return Utf8ToJString(env, json);
}
