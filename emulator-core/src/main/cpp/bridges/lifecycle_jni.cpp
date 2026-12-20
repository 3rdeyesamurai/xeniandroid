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

extern "C" JNIEXPORT jstring JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeHelloFromRust(
    JNIEnv* env, jclass /*clazz*/) {
  const char* msg = xe_hello_from_rust();
  return env->NewStringUTF(msg ? msg : "");
}

extern "C" JNIEXPORT jlong JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeHostPageSize(
    JNIEnv* /*env*/, jclass /*clazz*/) {
  return static_cast<jlong>(xe_page_size_bytes());
}

extern "C" JNIEXPORT jlong JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeTelemetryHeaderSize(
    JNIEnv* /*env*/, jclass /*clazz*/) {
  return static_cast<jlong>(xe_telemetry_header_size());
}

extern "C" JNIEXPORT jlong JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeTelemetrySlotSize(
    JNIEnv* /*env*/, jclass /*clazz*/) {
  return static_cast<jlong>(xe_telemetry_slot_size());
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeRtInit(
    JNIEnv* env, jclass /*clazz*/, jstring app_dir, jstring cache_dir,
    jstring driver_id, jboolean tu_debug_sysmem) {
  const std::string app = jstring_to_utf8(env, app_dir);
  const std::string cache = jstring_to_utf8(env, cache_dir);
  const std::string drv = jstring_to_utf8(env, driver_id);
  return xe_rt_init(
      reinterpret_cast<const uint8_t*>(app.data()), app.size(),
      reinterpret_cast<const uint8_t*>(cache.data()), cache.size(),
      reinterpret_cast<const uint8_t*>(drv.data()), drv.size(),
      tu_debug_sysmem ? 1 : 0);
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeRtShutdown(
    JNIEnv* /*env*/, jclass /*clazz*/) {
  return xe_rt_shutdown();
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeRtLaunchTitle(
    JNIEnv* env, jclass /*clazz*/, jstring uri_key, jstring override_toml) {
  const std::string uri = jstring_to_utf8(env, uri_key);
  const std::string toml = jstring_to_utf8(env, override_toml);
  return xe_rt_launch_title(
      reinterpret_cast<const uint8_t*>(uri.data()), uri.size(),
      reinterpret_cast<const uint8_t*>(toml.data()), toml.size());
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeRtStopTitle(
    JNIEnv* /*env*/, jclass /*clazz*/) {
  return xe_rt_stop_title();
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeRtSetPaused(
    JNIEnv* /*env*/, jclass /*clazz*/, jboolean paused) {
  return xe_rt_set_paused(paused ? 1 : 0);
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeRtCoreStatus(
    JNIEnv* /*env*/, jclass /*clazz*/) {
  return xe_rt_core_status();
}

extern "C" JNIEXPORT jstring JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeRtLastError(
    JNIEnv* env, jclass /*clazz*/) {
  char message[512];
  const size_t len = xe_rt_last_error(message, sizeof(message));
  return env->NewStringUTF(len ? message : "");
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeRtSetThermalMode(
    JNIEnv* /*env*/, jclass /*clazz*/, jboolean enabled) {
  return xe_rt_set_thermal_mode(enabled ? 1 : 0);
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeRtExportDiagnosticZip(
    JNIEnv* env, jclass /*clazz*/, jstring out_zip_path) {
  const std::string path = jstring_to_utf8(env, out_zip_path);
  return xe_rt_export_diagnostic_zip(
      reinterpret_cast<const uint8_t*>(path.data()), path.size());
}
