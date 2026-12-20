#include <android/native_window_jni.h>
#include <jni.h>
#include <mutex>

#include "xenia_android_ffi.h"

namespace {
std::mutex g_window_mutex;
ANativeWindow* g_active_window = nullptr;
}  // namespace

extern "C" JNIEXPORT jint JNICALL
Java_com_xenia_fold7_nativebridge_NativeRuntime_nativeRtUpdateSurface(
    JNIEnv* env, jclass /*clazz*/, jobject surface, jint width_px,
    jint height_px, jint posture, jboolean flex_split_enabled) {
  ANativeWindow* next = surface ? ANativeWindow_fromSurface(env, surface) : nullptr;
  {
    std::lock_guard<std::mutex> lock(g_window_mutex);
    if (g_active_window) {
      ANativeWindow_release(g_active_window);
    }
    g_active_window = next;
  }

  XeSurfaceUpdate update{};
  update.native_window_ptr = reinterpret_cast<uintptr_t>(next);
  update.width_px = width_px > 0 ? static_cast<uint32_t>(width_px) : 0;
  update.height_px = height_px > 0 ? static_cast<uint32_t>(height_px) : 0;
  update.posture = static_cast<uint8_t>(posture & 0xFF);
  update.flex_split_enabled = flex_split_enabled ? 1 : 0;
  return xe_rt_update_surface(&update);
}
