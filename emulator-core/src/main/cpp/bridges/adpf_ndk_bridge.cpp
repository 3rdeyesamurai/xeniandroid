#include <android/performance_hint.h>
#include <android/thermal.h>
#include <dlfcn.h>

#include <cmath>
#include <mutex>

#include "xenia_android_ffi.h"

namespace {

using FnThermalAcquire = AThermalManager* (*)();
using FnThermalRelease = void (*)(AThermalManager*);
using FnThermalHeadroom = float (*)(AThermalManager*, int32_t);
using FnHintGetMgr = APerformanceHintManager* (*)();
using FnHintCreate = APerformanceHintSession* (*)(APerformanceHintManager*,
                                                  const int32_t*, size_t,
                                                  int64_t);
using FnHintReport = int (*)(APerformanceHintSession*, int64_t);
using FnHintClose = void (*)(APerformanceHintSession*);

std::mutex g_adpf_mu;
AThermalManager* g_thermal_mgr = nullptr;
APerformanceHintSession* g_hint_session = nullptr;
FnThermalRelease g_fn_thermal_release = nullptr;
FnThermalHeadroom g_fn_thermal_headroom = nullptr;
FnHintReport g_fn_hint_report = nullptr;
FnHintClose g_fn_hint_close = nullptr;

}  // namespace

extern "C" int32_t xe_adpf_ndk_start(const int32_t* thread_ids,
                                     size_t thread_count,
                                     int64_t target_work_ns) {
  std::lock_guard<std::mutex> lock(g_adpf_mu);
  auto fn_acq = reinterpret_cast<FnThermalAcquire>(
      dlsym(RTLD_DEFAULT, "AThermal_acquireManager"));
  g_fn_thermal_release = reinterpret_cast<FnThermalRelease>(
      dlsym(RTLD_DEFAULT, "AThermal_releaseManager"));
  g_fn_thermal_headroom = reinterpret_cast<FnThermalHeadroom>(
      dlsym(RTLD_DEFAULT, "AThermal_getThermalHeadroom"));

  if (fn_acq && g_fn_thermal_headroom) {
    if (!g_thermal_mgr) g_thermal_mgr = fn_acq();
    xe_adpf_set_degraded(g_thermal_mgr ? 0 : 1);
  } else {
    xe_adpf_set_degraded(1);
  }

  auto fn_mgr = reinterpret_cast<FnHintGetMgr>(
      dlsym(RTLD_DEFAULT, "APerformanceHint_getManager"));
  auto fn_create = reinterpret_cast<FnHintCreate>(
      dlsym(RTLD_DEFAULT, "APerformanceHint_createSession"));
  g_fn_hint_report = reinterpret_cast<FnHintReport>(
      dlsym(RTLD_DEFAULT, "APerformanceHint_reportActualWorkDuration"));
  g_fn_hint_close = reinterpret_cast<FnHintClose>(
      dlsym(RTLD_DEFAULT, "APerformanceHint_closeSession"));

  if (fn_mgr && fn_create && thread_ids && thread_count > 0 &&
      target_work_ns > 0) {
    if (APerformanceHintManager* mgr = fn_mgr()) {
      if (g_hint_session && g_fn_hint_close) {
        g_fn_hint_close(g_hint_session);
        g_hint_session = nullptr;
      }
      g_hint_session =
          fn_create(mgr, thread_ids, thread_count, target_work_ns);
    }
  }
  return XE_STATUS_OK;
}

extern "C" int32_t xe_adpf_ndk_poll_headroom(float* out_headroom) {
  std::lock_guard<std::mutex> lock(g_adpf_mu);
  if (!g_thermal_mgr || !g_fn_thermal_headroom) {
    return XE_STATUS_UNSUPPORTED_PLATFORM_API;
  }
  const float hr = g_fn_thermal_headroom(g_thermal_mgr, 5);
  if (std::isnan(hr) || hr < 0.0f) {
    return XE_STATUS_UNSUPPORTED_PLATFORM_API;
  }
  xe_adpf_report_thermal_headroom(hr);
  if (out_headroom) *out_headroom = hr;
  return XE_STATUS_OK;
}

extern "C" int32_t xe_adpf_ndk_report_work(int64_t actual_work_ns) {
  std::lock_guard<std::mutex> lock(g_adpf_mu);
  if (!g_hint_session || !g_fn_hint_report || actual_work_ns <= 0) {
    return XE_STATUS_UNSUPPORTED_PLATFORM_API;
  }
  return g_fn_hint_report(g_hint_session, actual_work_ns) == 0
             ? XE_STATUS_OK
             : XE_STATUS_INTERNAL_ERROR;
}

extern "C" void xe_adpf_ndk_stop(void) {
  std::lock_guard<std::mutex> lock(g_adpf_mu);
  if (g_hint_session && g_fn_hint_close) {
    g_fn_hint_close(g_hint_session);
    g_hint_session = nullptr;
  }
  if (g_thermal_mgr && g_fn_thermal_release) {
    g_fn_thermal_release(g_thermal_mgr);
    g_thermal_mgr = nullptr;
  }
}
