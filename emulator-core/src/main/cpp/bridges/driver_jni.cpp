#include <jni.h>

#include <cstdint>
#include <string>
#include <vector>

#include "xenia_android_ffi.h"

extern "C" int32_t xe_vulkan_open_turnip_driver(
    const uint8_t* driver_id_utf8, size_t driver_id_len,
    const uint8_t* native_lib_dir_utf8, size_t native_lib_dir_len,
    uint8_t enable_sysmem_fallback);

namespace {

constexpr size_t kMaxDriverJsonBytes = 1024 * 1024;

std::string jstring_to_utf8(JNIEnv* env, jstring s) {
  if (!s) return {};
  const char* chars = env->GetStringUTFChars(s, nullptr);
  if (!chars) {
    if (env->ExceptionCheck()) env->ExceptionClear();
    return {};
  }
  std::string out(chars);
  env->ReleaseStringUTFChars(s, chars);
  return out;
}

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
    return env->NewStringUTF("[]");
  }
  std::string json(reinterpret_cast<const char*>(buf.data()), out_len);
  return env->NewStringUTF(json.c_str());
}

extern "C" JNIEXPORT jstring JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeDriverImportZip(
    JNIEnv* env, jclass /*clazz*/, jint zip_fd, jstring expected_sha256,
    jstring extract_root) {
  const std::string sha = jstring_to_utf8(env, expected_sha256);
  const std::string root = jstring_to_utf8(env, extract_root);
  std::vector<uint8_t> buf(8192);
  size_t out_len = 0;
  const int32_t rc = xe_driver_import_zip_fd(
      static_cast<int32_t>(zip_fd),
      reinterpret_cast<const uint8_t*>(sha.data()), sha.size(),
      reinterpret_cast<const uint8_t*>(root.data()), root.size(), buf.data(),
      buf.size(), &out_len);
  if (rc != XE_STATUS_OK) {
    const std::string err =
        std::string("{\"error_code\":") + std::to_string(rc) + "}";
    return env->NewStringUTF(err.c_str());
  }
  std::string json(reinterpret_cast<const char*>(buf.data()), out_len);
  return env->NewStringUTF(json.c_str());
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeDriverSelect(
    JNIEnv* env, jclass /*clazz*/, jstring driver_id) {
  const std::string id = jstring_to_utf8(env, driver_id);
  return xe_driver_select(reinterpret_cast<const uint8_t*>(id.data()),
                          id.size());
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeDriverDelete(
    JNIEnv* env, jclass /*clazz*/, jstring driver_id) {
  const std::string id = jstring_to_utf8(env, driver_id);
  return xe_driver_delete(reinterpret_cast<const uint8_t*>(id.data()),
                          id.size());
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeOpenVulkanDriver(
    JNIEnv* env, jclass /*clazz*/, jstring driver_id, jstring native_lib_dir,
    jboolean enable_sysmem_fallback) {
  const std::string id = jstring_to_utf8(env, driver_id);
  const std::string lib_dir = jstring_to_utf8(env, native_lib_dir);
  return xe_vulkan_open_turnip_driver(
      reinterpret_cast<const uint8_t*>(id.data()), id.size(),
      reinterpret_cast<const uint8_t*>(lib_dir.data()), lib_dir.size(),
      enable_sysmem_fallback ? 1 : 0);
}
