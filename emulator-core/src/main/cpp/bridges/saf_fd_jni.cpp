#include <jni.h>
#include <string>

#include "xenia_android_ffi.h"

namespace {
std::string jstring_to_utf8(JNIEnv* env, jstring s) {
  if (!s) return {};
  const char* chars = env->GetStringUTFChars(s, nullptr);
  if (!chars) return {};
  std::string out(chars);
  env->ReleaseStringUTFChars(s, chars);
  return out;
}
}  // namespace

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeSafRegisterFd(
    JNIEnv* env, jclass /*clazz*/, jstring uri_key, jint detached_fd,
    jlong size_bytes) {
  const std::string uri = jstring_to_utf8(env, uri_key);
  const uint64_t sz = size_bytes > 0 ? static_cast<uint64_t>(size_bytes) : 0;
  return xe_saf_register_fd(
      reinterpret_cast<const uint8_t*>(uri.data()), uri.size(),
      static_cast<int32_t>(detached_fd), sz);
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeSafUnregisterFd(
    JNIEnv* env, jclass /*clazz*/, jstring uri_key) {
  const std::string uri = jstring_to_utf8(env, uri_key);
  return xe_saf_unregister_fd(
      reinterpret_cast<const uint8_t*>(uri.data()), uri.size());
}

extern "C" JNIEXPORT jlong JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeSafResolveHandle(
    JNIEnv* env, jclass /*clazz*/, jstring uri_key) {
  const std::string uri = jstring_to_utf8(env, uri_key);
  uint64_t handle = 0;
  if (xe_saf_resolve_handle(reinterpret_cast<const uint8_t*>(uri.data()),
                            uri.size(), &handle) != XE_STATUS_OK) {
    return 0;
  }
  return static_cast<jlong>(handle);
}
