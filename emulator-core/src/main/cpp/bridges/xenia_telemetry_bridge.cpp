#include <jni.h>
#include <string>

#include "xenia_android_ffi.h"

namespace xe::android::telemetry {

int32_t on_frame_presented(const XeFrameMetrics& metrics,
                           XeFramePacingTarget* out_target) noexcept {
  return xe_rt_on_frame_presented(&metrics, out_target);
}

int32_t step_adpf(uint64_t actual_work_ns, uint64_t now_monotonic_ns,
                  XeFramePacingTarget* out_target) noexcept {
  return xe_adpf_step(actual_work_ns, now_monotonic_ns, out_target);
}

}  // namespace xe::android::telemetry

extern "C" JNIEXPORT jstring JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeTelSnapshotHud(
    JNIEnv* env, jclass /*clazz*/) {
  char buf[512];
  size_t out_len = 0;
  const int32_t rc = xe_tel_snapshot_hud(
      reinterpret_cast<uint8_t*>(buf), sizeof(buf) - 1, &out_len);
  if (rc != XE_STATUS_OK) {
    return env->NewStringUTF("{}");
  }
  buf[out_len < sizeof(buf) ? out_len : sizeof(buf) - 1] = '\0';
  return env->NewStringUTF(buf);
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeTelExport(
    JNIEnv* env, jclass /*clazz*/, jstring out_path, jint format) {
  if (!out_path) return XE_STATUS_INVALID_ARG;
  const char* chars = env->GetStringUTFChars(out_path, nullptr);
  if (!chars) return XE_STATUS_INVALID_ARG;
  std::string path(chars);
  env->ReleaseStringUTFChars(out_path, chars);
  return xe_tel_export(reinterpret_cast<const uint8_t*>(path.data()),
                       path.size(), static_cast<uint8_t>(format & 0xFF));
}
