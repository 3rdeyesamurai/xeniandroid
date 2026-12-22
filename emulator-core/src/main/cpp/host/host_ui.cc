#include "host_ui.h"

#include <memory>

#include "xenia/ui/surface_android.h"

namespace fold7 {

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
  });
  if (!queued) {
    paint_pending_.store(false, std::memory_order_release);
  }
}

}  // namespace fold7
