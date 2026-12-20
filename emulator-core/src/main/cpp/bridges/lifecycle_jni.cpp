#include <jni.h>

#include "xenia_android_ffi.h"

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
