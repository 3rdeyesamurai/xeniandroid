#include <jni.h>
#include <algorithm>
#include <string>
#include <string_view>

#include "jni_utf8.h"
#include "xenia_android_ffi.h"

namespace {
using fold7_jni::JStringToUtf8;
using fold7_jni::Utf8ToJString;
}  // namespace

extern "C" JNIEXPORT jstring JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeHelloFromRust(
    JNIEnv* env, jclass /*clazz*/) {
  const char* msg = xe_hello_from_rust();
  return Utf8ToJString(env, msg ? msg : "");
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
  const std::string app = JStringToUtf8(env, app_dir);
  const std::string cache = JStringToUtf8(env, cache_dir);
  const std::string drv = JStringToUtf8(env, driver_id);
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
  const std::string uri = JStringToUtf8(env, uri_key);
  const std::string toml = JStringToUtf8(env, override_toml);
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
  // The runtime reports the full length; the buffer holds at most cap - 1 bytes.
  return Utf8ToJString(
      env, std::string_view(message, std::min(len, sizeof(message) - 1)));
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeRtSetThermalMode(
    JNIEnv* /*env*/, jclass /*clazz*/, jboolean enabled) {
  return xe_rt_set_thermal_mode(enabled ? 1 : 0);
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeRtSetFpsFloor(
    JNIEnv* /*env*/, jclass /*clazz*/, jint fps) {
  if (fps < 0) {
    return XE_STATUS_INVALID_ARG;
  }
  return xe_rt_set_fps_floor(static_cast<uint32_t>(fps));
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeRtFlushPgoProfile(
    JNIEnv* env, jclass /*clazz*/, jstring profraw_path) {
  const std::string path = JStringToUtf8(env, profraw_path);
  return xe_rt_flush_pgo_profile(
      reinterpret_cast<const uint8_t*>(path.data()), path.size());
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeRtExportDiagnosticZip(
    JNIEnv* env, jclass /*clazz*/, jstring out_zip_path) {
  const std::string path = JStringToUtf8(env, out_zip_path);
  return xe_rt_export_diagnostic_zip(
      reinterpret_cast<const uint8_t*>(path.data()), path.size());
}
