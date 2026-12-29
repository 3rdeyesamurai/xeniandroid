#include <jni.h>

#include "xenia_android_ffi.h"

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeUiTouch(
    JNIEnv* /*env*/, jclass /*clazz*/, jint pointer_id, jint action, jfloat x,
    jfloat y) {
  if (pointer_id < 0 || action < 0 || action > 3) {
    return XE_STATUS_INVALID_ARG;
  }
  return xe_rt_ui_touch(static_cast<uint32_t>(pointer_id),
                        static_cast<uint8_t>(action), x, y);
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeUiKey(
    JNIEnv* /*env*/, jclass /*clazz*/, jint virtual_key, jboolean down) {
  if (virtual_key <= 0 || virtual_key > 0xFFFF) {
    return XE_STATUS_INVALID_ARG;
  }
  return xe_rt_ui_key(static_cast<uint16_t>(virtual_key),
                      down == JNI_TRUE ? 1 : 0);
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeUiChar(
    JNIEnv* /*env*/, jclass /*clazz*/, jint utf16) {
  if (utf16 <= 0 || utf16 > 0xFFFF) {
    return XE_STATUS_INVALID_ARG;
  }
  return xe_rt_ui_char(static_cast<uint16_t>(utf16));
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeUiWantsText(
    JNIEnv* /*env*/, jclass /*clazz*/) {
  uint8_t wants = 0;
  const int32_t rc = xe_rt_ui_wants_text(&wants);
  if (rc != XE_STATUS_OK) {
    return rc;
  }
  return wants ? 1 : 0;
}
