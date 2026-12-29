#include <jni.h>

#include "xenia_android_ffi.h"

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeInputPushMotion(
    JNIEnv* /*env*/, jclass /*clazz*/, jint player_idx, jint device_id,
    jfloat lx, jfloat ly, jfloat rx, jfloat ry, jfloat ltrigger,
    jfloat rtrigger, jfloat brake, jfloat gas, jfloat hat_x, jfloat hat_y) {
  if (player_idx < 0) return XE_STATUS_INVALID_ARG;
  XeRawMotionAxes raw{};
  raw.device_id = static_cast<int32_t>(device_id);
  raw.left_x = lx;
  raw.left_y = ly;
  raw.right_x = rx;
  raw.right_y = ry;
  raw.ltrigger = ltrigger;
  raw.rtrigger = rtrigger;
  raw.brake = brake;
  raw.gas = gas;
  raw.hat_x = hat_x;
  raw.hat_y = hat_y;
  return xe_input_push_motion(static_cast<uint32_t>(player_idx), &raw);
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeInputPushKey(
    JNIEnv* /*env*/, jclass /*clazz*/, jint player_idx, jint key_code,
    jboolean pressed) {
  if (player_idx < 0) return XE_STATUS_INVALID_ARG;
  return xe_input_push_key(static_cast<uint32_t>(player_idx),
                           static_cast<int32_t>(key_code),
                           pressed ? 1 : 0);
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeInputSetMapping(
    JNIEnv* /*env*/, jclass /*clazz*/, jint player_idx, jint android_keycode,
    jint xinput_button_mask) {
  if (player_idx < 0) return XE_STATUS_INVALID_ARG;
  return xe_input_set_mapping(static_cast<uint32_t>(player_idx),
                              static_cast<int32_t>(android_keycode),
                              static_cast<uint32_t>(xinput_button_mask));
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeInputSetDeadzone(
    JNIEnv* /*env*/, jclass /*clazz*/, jint player_idx, jfloat deadzone) {
  if (player_idx < 0) return XE_STATUS_INVALID_ARG;
  return xe_input_set_deadzone(static_cast<uint32_t>(player_idx), deadzone);
}

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeInputSetConnected(
    JNIEnv* /*env*/, jclass /*clazz*/, jint player_idx, jboolean connected) {
  if (player_idx < 0) return XE_STATUS_INVALID_ARG;
  return xe_input_set_connected(static_cast<uint32_t>(player_idx),
                                connected ? 1 : 0);
}
