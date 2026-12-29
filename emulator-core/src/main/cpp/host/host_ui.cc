#include "host_ui.h"

#include <android/hardware_buffer.h>
#include <dlfcn.h>

#include <cstdarg>
#include <memory>
#include <utility>

#include "xenia/base/logging.h"
#include "xenia/ui/surface_android.h"
#include "xenia_android_ffi.h"

namespace fold7 {

namespace {

// libnativewindow exports the interceptor but the NDK headers do not declare it.
using PerformFn = int (*)(ANativeWindow*, int, va_list);
using PerformInterceptor = int (*)(ANativeWindow*, PerformFn, void*, int,
                                   va_list);
using SetPerformInterceptorFn = int (*)(ANativeWindow*, PerformInterceptor,
                                        void*);
constexpr int kSetUsage64 = 30;  // NATIVE_WINDOW_SET_USAGE64

int CallPerform(PerformFn perform, ANativeWindow* window, int operation, ...) {
  va_list args;
  va_start(args, operation);
  const int result = perform(window, operation, args);
  va_end(args);
  return result;
}

int LinearBuffersInterceptor(ANativeWindow* window, PerformFn perform, void*,
                             int operation, va_list args) {
  if (operation != kSetUsage64) {
    return perform(window, operation, args);
  }
  const uint64_t usage = va_arg(args, uint64_t) |
                         AHARDWAREBUFFER_USAGE_CPU_READ_OFTEN |
                         AHARDWAREBUFFER_USAGE_CPU_WRITE_OFTEN;
  return CallPerform(perform, window, operation, usage);
}

// Turnip cannot read the compression (UBWC) state of this phone's gralloc
// buffers and draws into them as linear, which the display shows as black.
// CPU access makes gralloc allocate them linear. The device's own driver keeps
// compressed buffers.
void RequestLinearBuffers(ANativeWindow* window) {
  if (!xe_vulkan_custom_driver_active()) {
    return;
  }
  static const auto set_interceptor = reinterpret_cast<SetPerformInterceptorFn>(
      dlsym(RTLD_DEFAULT, "ANativeWindow_setPerformInterceptor"));
  const int result =
      set_interceptor
          ? set_interceptor(window, LinearBuffersInterceptor, nullptr)
          : -1;
  XELOGI("HostWindow: linear display buffers for the custom driver: {}",
         result == 0 ? "requested" : "unavailable");
}

}  // namespace

void HostAppContext::NotifyUILoopOfPendingFunctions() {
  {
    std::lock_guard<std::mutex> lock(mutex_);
    notified_ = true;
  }
  cv_.notify_one();
}

void HostAppContext::PlatformQuitFromUIThread() {
  {
    std::lock_guard<std::mutex> lock(mutex_);
    quit_ = true;
  }
  cv_.notify_one();
}

void HostAppContext::RunLoop(std::chrono::milliseconds tick_period,
                             const std::function<void()>& on_tick) {
  auto next_tick = std::chrono::steady_clock::now() + tick_period;
  while (true) {
    ExecutePendingFunctionsFromUIThread();
    {
      std::unique_lock<std::mutex> lock(mutex_);
      cv_.wait_until(lock, next_tick, [this] { return notified_ || quit_; });
      notified_ = false;
      if (quit_) {
        break;
      }
    }
    const auto now = std::chrono::steady_clock::now();
    if (now >= next_tick) {
      next_tick = now + tick_period;
      on_tick();
    }
  }
  ExecutePendingFunctionsFromUIThread();
}

HostWindow::~HostWindow() {
  EnterDestructor();
  if (native_window_) {
    ANativeWindow_release(native_window_);
    native_window_ = nullptr;
  }
}

void HostWindow::SetNativeWindow(ANativeWindow* window, uint32_t width,
                                 uint32_t height) {
  if (window && window == native_window_) {
    // The window is held by this object, so an equal pointer is the same
    // surface and only its size can have changed.
    if (!width || !height) {
      const int32_t w = ANativeWindow_getWidth(window);
      const int32_t h = ANativeWindow_getHeight(window);
      width = width ? width : (w > 0 ? uint32_t(w) : 0);
      height = height ? height : (h > 0 ? uint32_t(h) : 0);
    }
    if (width && height) {
      OnDesiredLogicalSizeUpdate(SizeToLogical(width), SizeToLogical(height));
    }
    WindowDestructionReceiver destruction_receiver(this);
    OnActualSizeUpdate(width, height, destruction_receiver);
    return;
  }

  // The presenter's swapchain references the old window, so it lets go first.
  OnSurfaceChanged(false);
  if (native_window_) {
    ANativeWindow_release(native_window_);
    native_window_ = nullptr;
  }
  if (window) {
    ANativeWindow_acquire(window);
    native_window_ = window;
    RequestLinearBuffers(window);
    SetContentFrameRate(content_fps_);
    if (!width || !height) {
      const int32_t w = ANativeWindow_getWidth(window);
      const int32_t h = ANativeWindow_getHeight(window);
      width = w > 0 ? uint32_t(w) : 0;
      height = h > 0 ? uint32_t(h) : 0;
    }
  } else {
    width = 0;
    height = 0;
  }
  if (width && height) {
    OnDesiredLogicalSizeUpdate(SizeToLogical(width), SizeToLogical(height));
  }
  WindowDestructionReceiver destruction_receiver(this);
  OnActualSizeUpdate(width, height, destruction_receiver);
  if (destruction_receiver.IsWindowDestroyed()) {
    return;
  }
  OnSurfaceChanged(window != nullptr);
}

void HostWindow::SetContentFrameRate(uint32_t fps) {
  content_fps_ = fps;
  if (native_window_ && fps) {
    // A hint: the compositor picks the mode, and a refusal changes nothing.
    ANativeWindow_setFrameRate(native_window_, static_cast<float>(fps),
                               ANATIVEWINDOW_FRAME_RATE_COMPATIBILITY_DEFAULT);
  }
}

void HostWindow::RequestCloseImpl() {
  WindowDestructionReceiver destruction_receiver(this);
  OnBeforeClose(destruction_receiver);
  if (destruction_receiver.IsWindowDestroyed()) {
    return;
  }
  OnAfterClose();
}

std::unique_ptr<xe::ui::Surface> HostWindow::CreateSurfaceImpl(
    xe::ui::Surface::TypeFlags allowed_types) {
  if ((allowed_types & xe::ui::Surface::kTypeFlag_AndroidNativeWindow) &&
      native_window_) {
    return std::make_unique<xe::ui::AndroidNativeWindowSurface>(native_window_);
  }
  return nullptr;
}

void HostWindow::RequestPaintImpl() {
  // Any thread. One queued paint covers every request made before it runs.
  if (paint_pending_.exchange(true, std::memory_order_acq_rel)) {
    return;
  }
  const bool queued = app_context().CallInUIThreadDeferred([this] {
    paint_pending_.store(false, std::memory_order_release);
    OnPaint();
    if (after_paint_) {
      after_paint_();
    }
  });
  if (!queued) {
    paint_pending_.store(false, std::memory_order_release);
  }
}

void HostWindow::SetAfterPaint(std::function<void()> after_paint) {
  after_paint_ = std::move(after_paint);
}

void HostWindow::DispatchTouch(uint32_t /*pointer_id*/,
                               xe::ui::TouchEvent::Action action, float x,
                               float y) {
  // ImGuiDrawer::OnTouchEvent writes the legacy io.MouseDown[] field.
  // ImGui 1.93 applies clicks from the event queue, which OnMouseDown/Up fill
  // through AddMouseButtonEvent, so a tap is delivered as mouse input.
  const int32_t ix = static_cast<int32_t>(x);
  const int32_t iy = static_cast<int32_t>(y);
  WindowDestructionReceiver destruction_receiver(this);
  xe::ui::MouseEvent move(this, xe::ui::MouseEvent::Button::kNone, ix, iy);
  OnMouseMove(move, destruction_receiver);
  if (destruction_receiver.IsWindowDestroyed()) {
    return;
  }
  if (action == xe::ui::TouchEvent::Action::kDown) {
    xe::ui::MouseEvent down(this, xe::ui::MouseEvent::Button::kLeft, ix, iy);
    OnMouseDown(down, destruction_receiver);
  } else if (action == xe::ui::TouchEvent::Action::kUp ||
             action == xe::ui::TouchEvent::Action::kCancel) {
    xe::ui::MouseEvent up(this, xe::ui::MouseEvent::Button::kLeft, ix, iy);
    OnMouseUp(up, destruction_receiver);
  }
}

void HostWindow::DispatchKey(xe::ui::VirtualKey key, bool down) {
  const uint16_t code = static_cast<uint16_t>(key);
  const bool prev = keys_down_.count(code) != 0;
  if (down) {
    keys_down_.insert(code);
  } else {
    keys_down_.erase(code);
  }
  xe::ui::KeyEvent e(this, key, down && prev ? 1 : 0, prev, false, false, false,
                     false);
  WindowDestructionReceiver destruction_receiver(this);
  if (down) {
    OnKeyDown(e, destruction_receiver);
  } else {
    OnKeyUp(e, destruction_receiver);
  }
}

void HostWindow::DispatchChar(uint16_t utf16) {
  if (!utf16) {
    return;
  }
  // ImGuiDrawer::OnKeyChar reads the UTF-16 code unit from virtual_key().
  xe::ui::KeyEvent e(this, static_cast<xe::ui::VirtualKey>(utf16), 0, false,
                     false, false, false, false);
  WindowDestructionReceiver destruction_receiver(this);
  OnKeyChar(e, destruction_receiver);
}

}  // namespace fold7
