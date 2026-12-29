#pragma once

// Host UI plumbing: a WindowedAppContext pumped by a dedicated native thread
// and a Window that presents on the ANativeWindow the app hands over. Upstream's
// Android windowing classes are bound to a Java activity, so this host
// implements the two small interfaces itself and makes no JNI calls.

#include <android/native_window.h>

#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstdint>
#include <functional>
#include <mutex>
#include <unordered_set>

#include "xenia/ui/ui_event.h"
#include "xenia/ui/virtual_key.h"
#include "xenia/ui/window.h"
#include "xenia/ui/windowed_app_context.h"

namespace fold7 {

// Must be constructed on the thread that runs RunLoop: the base class treats
// the constructing thread as the UI thread.
class HostAppContext final : public xe::ui::WindowedAppContext {
 public:
  HostAppContext() = default;

  // Executes pending UI functions until QuitFromUIThread, calling on_tick
  // every tick_period on this thread.
  void RunLoop(std::chrono::milliseconds tick_period,
               const std::function<void()>& on_tick);

 protected:
  void NotifyUILoopOfPendingFunctions() override;
  void PlatformQuitFromUIThread() override;

 private:
  std::mutex mutex_;
  std::condition_variable cv_;
  bool notified_ = false;
  bool quit_ = false;
};

class HostWindow final : public xe::ui::Window {
 public:
  explicit HostWindow(xe::ui::WindowedAppContext& app_context)
      : Window(app_context, "Xenia", 1280, 720) {}
  ~HostWindow() override;

  uint32_t GetMediumDpi() const override { return 160; }

  // UI thread only. Replaces the surface the presenter draws to; null detaches.
  // The window keeps its own ANativeWindow reference.
  void SetNativeWindow(ANativeWindow* window, uint32_t width, uint32_t height);

  // UI thread only. Votes for the display rate the title presents at, so a
  // 120 Hz panel settles on a multiple of it instead of staying at its
  // maximum. The vote is repeated on every surface the window is given.
  void SetContentFrameRate(uint32_t fps);

  // UI thread only. Forwards a touch as mouse press/move/release, and a key or
  // UTF-16 character, to the window's input listeners (the ImGui drawer, while
  // a dialog is open). Mouse events are used because ImGui 1.93 reads clicks
  // from AddMouseButtonEvent, which ImGuiDrawer emits for mouse input.
  void DispatchTouch(uint32_t pointer_id, xe::ui::TouchEvent::Action action,
                     float x, float y);
  void DispatchKey(xe::ui::VirtualKey key, bool down);
  void DispatchChar(uint16_t utf16);

  // UI thread only. Called after each paint so the host can refresh dialog
  // input flags once ImGui has processed the latest frame.
  void SetAfterPaint(std::function<void()> after_paint);

 protected:
  bool OpenImpl() override { return true; }
  void RequestCloseImpl() override;
  std::unique_ptr<xe::ui::Surface> CreateSurfaceImpl(
      xe::ui::Surface::TypeFlags allowed_types) override;
  void RequestPaintImpl() override;

 private:
  ANativeWindow* native_window_ = nullptr;
  uint32_t content_fps_ = 0;
  std::atomic<bool> paint_pending_{false};
  std::function<void()> after_paint_;
  std::unordered_set<uint16_t> keys_down_;
};

}  // namespace fold7
