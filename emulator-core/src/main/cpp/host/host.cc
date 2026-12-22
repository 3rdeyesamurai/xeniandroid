// Emulator host (ADR-0011): implements xenia_host.h on top of the patched
// Xenia core. It plays the role of upstream's desktop app: a UI thread with a
// window the presenter draws to, and an emulator thread that sets the core up
// and starts a title.

#include <android/api-level.h>
#include <android/native_window.h>
#include <dlfcn.h>

#include <algorithm>
#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstdint>
#include <cstring>
#include <exception>
#include <filesystem>
#include <fstream>
#include <future>
#include <memory>
#include <mutex>
#include <string>
#include <string_view>
#include <system_error>
#include <thread>
#include <unordered_set>
#include <vector>

#include "host_audio.h"
#include "host_input.h"
#include "host_ui.h"
#include "xenia/base/platform.h"
#include "xenia/base/clock.h"
#include "xenia/base/logging.h"
#include "xenia/base/main_android.h"
#include "xenia/base/platform_arm64.h"
#include "xenia/base/threading.h"
#include "xenia/config.h"
#include "xenia/emulator.h"
#include "xenia/gpu/gpu_flags.h"
#include "xenia/gpu/graphics_system.h"
#include "xenia/gpu/vulkan/vulkan_graphics_system.h"
#include "xenia/kernel/kernel_state.h"
#include "xenia/kernel/util/object_table.h"
#include "xenia/kernel/xthread.h"
#include "xenia/ui/graphics_provider.h"
#include "xenia/ui/imgui_drawer.h"
#include "xenia/ui/immediate_drawer.h"
#include "xenia/ui/presenter.h"
#include "xenia_android_ffi.h"
#include "xenia_host.h"

DECLARE_uint32(internal_display_resolution_x);
DECLARE_uint32(internal_display_resolution_y);

namespace fold7 {

using xe::X_STATUS;

namespace {

constexpr std::chrono::milliseconds kTickPeriod(500);
// Orders the ImGui drawer among the presenter's UI drawers; it is the only one.
constexpr size_t kZOrderImGui = 1;
// The console's video output rate: what a title with no frame limit presents
// at.
constexpr uint32_t kGuestRefreshHz = 60;

struct Host {
  // Set once by xe_host_start, before the UI thread exists.
  std::filesystem::path storage_root;
  std::filesystem::path content_root;
  std::filesystem::path cache_root;
  std::mutex start_mutex;
  std::atomic<bool> started{false};

  // Created on and owned by the UI thread for the life of the process; never
  // destroyed because the title's threads outlive any orderly teardown.
  HostAppContext* context = nullptr;
  HostWindow* window = nullptr;
  std::thread ui_thread;

  // UI thread only. The drawer answers the guest's dialogs and toasts; it is
  // created before the emulator and outlives every use the emulator makes of
  // it. The immediate drawer and `attached_presenter` belong to the graphics
  // system the window currently shows.
  std::unique_ptr<xe::ui::ImGuiDrawer> imgui_drawer;
  std::unique_ptr<xe::ui::ImmediateDrawer> immediate_drawer;
  xe::ui::Presenter* attached_presenter = nullptr;
  // True while the emulator's graphics system is wired to the window; false
  // from just before a shutdown replaces it. Tick reads the graphics system
  // only while this holds.
  std::atomic<bool> graphics_attached{false};
  // Held while the pause sweep reads the kernel's thread list and while the
  // flag above is cleared, so the list is never read after the kernel goes.
  std::mutex sweep_mutex;

  // Lifecycle. `guest_started` becomes true just before LaunchPath and means
  // the process has to be restarted before the next launch.
  std::mutex mutex;
  uint8_t state = XE_HOST_STATE_IDLE;
  bool guest_started = false;
  std::string error;

  // Pause. `want_paused` is set under `mutex`; the pause worker moves the
  // state toward it.
  std::atomic<bool> want_paused{false};
  std::condition_variable pause_cv;
  std::thread pause_thread;

  std::atomic<bool> thermal_started{false};
  std::atomic<bool> watcher_started{false};
  std::thread title_watcher;

  // Emulator thread (and the launch call that joins it).
  std::thread emulator_thread;
  std::unique_ptr<xe::Emulator> emulator;
  bool config_loaded = false;
  enum class Setup { kNone, kAttempted, kDone } setup = Setup::kNone;

  std::atomic<uint64_t> frame_count{0};
  std::atomic<uint32_t> fps_milli{0};
  std::atomic<uint32_t> title_id{0};

  // UI thread only.
  uint32_t last_raw_frame = 0;
  uint64_t frame_total = 0;
  // The profile's own framerate_limit as loaded for the title, and the limit
  // last handed to upstream.
  uint32_t profile_fps_limit = 0;
  uint32_t applied_fps_limit = 0;
};

Host& H() {
  static Host* host = new Host;
  return *host;
}

void SetError(Host& h, const std::string& message) {
  XELOGE("{}", message);
  std::lock_guard<std::mutex> lock(h.mutex);
  h.error = message;
}

// Ends a launch that did not reach a running title. A stop requested while it
// booted ends in IDLE, since nothing is left to restart; `guest_backed_out`
// says the launch had passed BeginGuest and was undone. The error text stays.
void Fail(Host& h, const std::string& message, bool guest_backed_out = false) {
  XELOGE("{}", message);
  std::lock_guard<std::mutex> lock(h.mutex);
  h.error = message;
  if (h.state == XE_HOST_STATE_BOOTING) {
    h.state = XE_HOST_STATE_FAILED;
    if (guest_backed_out) {
      h.guest_started = false;
    }
  } else if (h.state == XE_HOST_STATE_STOPPING &&
             (!h.guest_started || guest_backed_out)) {
    h.state = XE_HOST_STATE_IDLE;
    h.guest_started = false;
  }
}

std::string WithStatus(const char* what, X_STATUS status) {
  char buffer[96];
  std::snprintf(buffer, sizeof(buffer), "%s (status %08X)", what,
                static_cast<unsigned>(status));
  return buffer;
}

// Plain words for the common results of Emulator::LaunchPath.
const char* LaunchFailureReason(X_STATUS status) {
  switch (static_cast<uint32_t>(status)) {
    case 0xC00000BB:  // X_STATUS_NOT_SUPPORTED
      return "the file is not a disc image, package or executable the "
             "emulator can launch";
    case 0xC0000034:  // X_STATUS_OBJECT_NAME_NOT_FOUND
    case 0xC000000F:  // X_STATUS_NO_SUCH_FILE
      return "the file was not found";
    case 0xC0000225:  // X_STATUS_NOT_FOUND
      return "the title's executable is missing or could not be loaded";
    case 0xC0000001:  // X_STATUS_UNSUCCESSFUL
      return "the title could not be started";
    default:
      return nullptr;
  }
}

std::string LaunchFailureMessage(X_STATUS status) {
  std::string message = "Launching the title failed";
  if (const char* reason = LaunchFailureReason(status)) {
    message += std::string(": ") + reason;
  }
  char code[32];
  std::snprintf(code, sizeof(code), " (status %08X)",
                static_cast<unsigned>(status));
  return message + code;
}

// UI thread. Detaches the title's presenter from the window and releases the
// drawer's use of it, while the graphics system is still alive.
void DetachPresenterWiring(Host& h) {
  {
    std::lock_guard<std::mutex> sweep(h.sweep_mutex);
    h.graphics_attached.store(false, std::memory_order_release);
  }
  if (h.imgui_drawer) {
    h.imgui_drawer->SetPresenterAndImmediateDrawer(nullptr, nullptr);
  }
  h.immediate_drawer.reset();
  h.window->SetPresenter(nullptr);
  h.attached_presenter = nullptr;
}

// UI thread. Shows the emulator's current graphics system in the window and
// lets the drawer paint over it. Does nothing when it is already wired.
void AttachPresenterWiring(Host& h) {
  xe::gpu::GraphicsSystem* graphics =
      h.emulator ? h.emulator->graphics_system() : nullptr;
  xe::ui::Presenter* presenter = graphics ? graphics->presenter() : nullptr;
  if (!presenter || presenter == h.attached_presenter) {
    return;
  }
  DetachPresenterWiring(h);
  h.window->SetPresenter(presenter);
  h.attached_presenter = presenter;
  h.immediate_drawer = graphics->provider()->CreateImmediateDrawer();
  if (h.immediate_drawer) {
    h.immediate_drawer->SetPresenter(presenter);
    h.imgui_drawer->SetPresenterAndImmediateDrawer(presenter,
                                                   h.immediate_drawer.get());
  }
  h.graphics_attached.store(true, std::memory_order_release);
}

void DetachPresenterSynchronous(Host& h) {
  if (!h.context) {
    return;
  }
  h.context->CallInUIThreadSynchronous([&h] { DetachPresenterWiring(h); });
}

// Creates the drawer on the UI thread. The font comes from the embedded
// buffers (custom_font_path is empty by default and a missing file falls back
// to them), so no desktop font path is read.
bool CreateImGuiDrawer(Host& h) {
  bool created = false;
  h.context->CallInUIThreadSynchronous([&h, &created] {
    try {
      h.imgui_drawer =
          std::make_unique<xe::ui::ImGuiDrawer>(h.window, kZOrderImGui);
      created = true;
    } catch (...) {
    }
  });
  return created;
}

void StopThermal() {
  Host& h = H();
  if (h.thermal_started.exchange(false)) {
    xe_adpf_ndk_stop();
  }
}

// xe::FatalError aborts the process on Android, and the Vulkan provider
// reports a missing loader that way, so the handle is checked first. Upstream
// resolves both names from it.
bool CheckVulkanLoader(std::string* error) {
  void* handle = xe_vulkan_get_injected_handle();
  if (!handle) {
    *error = "No Vulkan loader handle is available";
    return false;
  }
  if (!dlsym(handle, "vkGetInstanceProcAddr")) {
    *error = "The Vulkan loader handle does not export vkGetInstanceProcAddr";
    return false;
  }
  if (!dlsym(handle, "vkDestroyInstance")) {
    *error = "The Vulkan loader handle does not export vkDestroyInstance";
    return false;
  }
  return true;
}

// The title is over: the state becomes STOPPING with `message` unless a stop
// already did, and output and presentation end.
void EndTitle(Host& h, const char* message) {
  {
    std::lock_guard<std::mutex> lock(h.mutex);
    if (h.guest_started && h.state != XE_HOST_STATE_STOPPING) {
      h.state = XE_HOST_STATE_STOPPING;
      h.error = message;
    }
  }
  SetAudioOutputEnabled(false);
  StopThermal();
  h.context->CallInUIThreadDeferred([&h] { DetachPresenterWiring(h); });
}

// Called on a guest thread when the title asks to leave. Returning true keeps
// upstream from calling std::quick_exit; the guest thread then parks and the
// app restarts the process.
bool OnTitleExit(Host& h) {
  EndTitle(h, "The title exited");
  return true;
}

// Moves BOOTING to "the guest is about to start". False when a stop was
// requested first.
bool BeginGuest(Host& h) {
  std::lock_guard<std::mutex> lock(h.mutex);
  if (h.state != XE_HOST_STATE_BOOTING) {
    return false;
  }
  h.guest_started = true;
  return true;
}

void AbandonLaunch(Host& h) {
  DetachPresenterSynchronous(h);
  // The graphics and audio systems were built under this attempt's cvars.
  h.emulator->ShutdownSubsystems();
  std::lock_guard<std::mutex> lock(h.mutex);
  if (h.state == XE_HOST_STATE_STOPPING && !h.guest_started) {
    h.state = XE_HOST_STATE_IDLE;
  }
}

// Hooks upstream's in-process title relaunch needs, as its own front end
// registers them: the presenter wiring comes off before the old graphics
// system goes and goes back on for the new one.
void RegisterEmulatorListeners(Host& h) {
  xe::Emulator& emulator = *h.emulator;
  emulator.on_launch.AddListener(
      [&h](uint32_t /*title_id*/, const std::string_view /*title_name*/) {
        h.context->CallInUIThread([&h] {
          uint8_t state;
          {
            std::lock_guard<std::mutex> lock(h.mutex);
            state = h.state;
          }
          if (state == XE_HOST_STATE_BOOTING || state == XE_HOST_STATE_RUNNING ||
              state == XE_HOST_STATE_PAUSED) {
            AttachPresenterWiring(h);
          }
        });
      });
  emulator.on_title_closing.AddListener([&h] {
    h.context->CallInUIThreadSynchronous([&h] {
      if (h.imgui_drawer) {
        h.imgui_drawer->ClearDialogs();
      }
    });
  });
  emulator.on_before_shutdown.AddListener([&h] {
    h.context->CallInUIThreadSynchronous([&h] {
      DetachPresenterWiring(h);
      if (h.imgui_drawer) {
        h.imgui_drawer->ClearNotifications();
      }
    });
  });
  emulator.on_relaunch_failed.AddListener(
      [&h] { EndTitle(h, "The next title could not be launched"); });
  emulator.on_exit.AddListener([&h] { EndTitle(h, "The title ended"); });
}

void RunLaunch(Host& h, const std::string& path, bool reload_config) {
  xe::threading::set_name("Emulator");
  std::string error;
  if (!CheckVulkanLoader(&error)) {
    Fail(h, error);
    return;
  }

  if (!h.emulator) {
    config::SetupConfig(h.storage_root);
    h.config_loaded = true;
    // The title's preset goes in before the emulator reads any cvar.
    config::LoadGameConfigForFile(path);
    xe::arm64::InitFeatureFlags();
    h.emulator = std::make_unique<xe::Emulator>("", h.storage_root,
                                                h.content_root, h.cache_root);
    h.emulator->set_on_exit_to_dashboard([&h] { return OnTitleExit(h); });
    h.emulator->set_on_power_off([&h] { return OnTitleExit(h); });
    RegisterEmulatorListeners(h);
  } else if (reload_config) {
    config::ReloadConfig();
  }
  xe::Emulator& emulator = *h.emulator;

  if (h.setup != Host::Setup::kDone) {
    if (h.setup == Host::Setup::kAttempted) {
      // An earlier Setup failed part-way; start it from nothing.
      emulator.Shutdown();
    }
    h.setup = Host::Setup::kAttempted;
    if (!h.imgui_drawer && !CreateImGuiDrawer(h)) {
      Fail(h, "The dialog drawer could not be created");
      return;
    }
    const X_STATUS status = emulator.Setup(
        h.window, h.imgui_drawer.get(), true,
        [](xe::cpu::Processor* processor) -> std::unique_ptr<xe::apu::AudioSystem> {
          return std::make_unique<RustAudioSystem>(processor);
        },
        []() -> std::unique_ptr<xe::gpu::GraphicsSystem> {
          return std::make_unique<xe::gpu::vulkan::VulkanGraphicsSystem>();
        },
        [](xe::ui::Window* window)
            -> std::vector<std::unique_ptr<xe::hid::InputDriver>> {
          std::vector<std::unique_ptr<xe::hid::InputDriver>> drivers;
          drivers.push_back(std::make_unique<AndroidInputDriver>(window));
          return drivers;
        });
    if (XFAILED(status)) {
      Fail(h, WithStatus("Emulator setup failed", status));
      return;
    }
    emulator.MountStandardDrives();
    h.setup = Host::Setup::kDone;
  }

  // Per-title overrides must be applied before the graphics and audio systems
  // read their cvars.
  config::LoadGameConfigForFile(path);

  if (!emulator.graphics_system()) {
    // GraphicsSystem::Setup ends the process on a resolution outside these
    // bounds, so a profile with one fails the launch instead.
    const uint32_t res_x = cvars::internal_display_resolution_x;
    const uint32_t res_y = cvars::internal_display_resolution_y;
    if (!res_x || res_x > 1920 || !res_y || res_y > 1080) {
      Fail(h, "The profile's internal display resolution " +
                  std::to_string(res_x) + "x" + std::to_string(res_y) +
                  " is out of range: the width must be 1 to 1920 and the "
                  "height 1 to 1080");
      return;
    }
    const X_STATUS status = emulator.SetupSubsystems();
    if (XFAILED(status)) {
      emulator.ShutdownSubsystems();
      Fail(h, WithStatus("Graphics and audio setup failed", status));
      return;
    }
  }
  xe::ui::Presenter* presenter =
      emulator.graphics_system() ? emulator.graphics_system()->presenter()
                                 : nullptr;
  if (!presenter) {
    emulator.ShutdownSubsystems();
    Fail(h, "The graphics system has no presenter");
    return;
  }
  h.context->CallInUIThreadSynchronous([&h] { AttachPresenterWiring(h); });

  if (!BeginGuest(h)) {
    AbandonLaunch(h);
    return;
  }
  h.frame_count.store(0);
  h.fps_milli.store(0);
  h.title_id.store(0);
  h.context->CallInUIThreadSynchronous([&h] {
    h.last_raw_frame = xe::logging::GetFrameNumber();
    h.frame_total = 0;
    h.profile_fps_limit = cvars::framerate_limit;
    h.applied_fps_limit = h.profile_fps_limit;
    h.window->SetContentFrameRate(
        h.applied_fps_limit ? h.applied_fps_limit : kGuestRefreshHz);
  });

  const X_STATUS launch_status = emulator.LaunchPath(path);
  if (XFAILED(launch_status)) {
    // Whatever of the title loaded goes, as upstream does after a failed
    // launch, so the next launch starts from a clean emulator.
    std::string message = LaunchFailureMessage(launch_status);
    const std::string missing = emulator.TakeMissingXeFuFile();
    if (!missing.empty()) {
      message += ", missing system file " + missing;
    }
    DetachPresenterSynchronous(h);
    emulator.ResetTitle();
    Fail(h, message, true);
    return;
  }

  h.title_id.store(emulator.title_id());
  bool running = false;
  {
    std::lock_guard<std::mutex> lock(h.mutex);
    if (h.state == XE_HOST_STATE_BOOTING) {
      h.state = XE_HOST_STATE_RUNNING;
      h.error.clear();
      running = true;
      // Thermal headroom only; no hint session, which needs thread ids.
      if (!h.thermal_started.exchange(true)) {
        xe_adpf_ndk_start(nullptr, 0, 0);
      }
    }
  }
  // The title's main thread ending, by any path other than the exit callbacks,
  // is the end of the title. The wait returns for good once it has.
  if (running && !h.watcher_started.exchange(true)) {
    h.title_watcher = std::thread([&h] {
      xe::threading::set_name("Title Watcher");
      h.emulator->WaitUntilExit();
    });
  }
}

void EmulatorMain(Host* h, std::string path, bool reload_config) {
  try {
    RunLaunch(*h, path, reload_config);
  } catch (const std::exception& e) {
    Fail(*h, std::string("Launch failed: ") + e.what());
  } catch (...) {
    Fail(*h, "Launch failed with an unknown exception");
  }
}

// Every 500 ms on the UI thread.
void Tick(Host& h) {
  uint8_t state;
  {
    std::lock_guard<std::mutex> lock(h.mutex);
    state = h.state;
  }
  if (state != XE_HOST_STATE_BOOTING && state != XE_HOST_STATE_RUNNING) {
    return;
  }
  AudioTick();
  xe_rt_apply_thread_bins();
  // A relaunch replaces the graphics system; it is read only while wired.
  if (state != XE_HOST_STATE_RUNNING || !h.emulator ||
      !h.graphics_attached.load(std::memory_order_acquire)) {
    return;
  }
  xe::gpu::GraphicsSystem* graphics = h.emulator->graphics_system();
  if (!graphics) {
    return;
  }

  float headroom = 0.0f;
  xe_adpf_ndk_poll_headroom(&headroom);

  const float fps = graphics->GetFramesPerSecond();
  const uint32_t raw_frame = xe::logging::GetFrameNumber();
  h.frame_total += static_cast<uint32_t>(raw_frame - h.last_raw_frame);
  h.last_raw_frame = raw_frame;
  h.frame_count.store(h.frame_total);
  h.fps_milli.store(fps > 0.0f ? static_cast<uint32_t>(fps * 1000.0f) : 0);
  h.title_id.store(h.emulator->title_id());

  // A window with no swaps (loading) has no average to report.
  if (fps <= 0.0f) {
    return;
  }
  XeFrameMetrics metrics{};
  metrics.frame_index = h.frame_total;
  metrics.frame_time_ns = static_cast<uint64_t>(1.0e9 / fps);
  // The CPU/GPU split is not measured; the average stands in for both.
  metrics.cpu_work_ns = metrics.frame_time_ns;
  XeFramePacingTarget target{};
  if (xe_rt_on_frame_presented(&metrics, &target) != XE_STATUS_OK) {
    return;
  }
  // The governor's target holds the title back only while it is throttling
  // for heat; otherwise the profile's own limit (0 is unlimited) stands.
  uint32_t limit = h.profile_fps_limit;
  if (target.thermal_tier != 0 && target.target_fps != 0) {
    limit = limit != 0 ? std::min(limit, target.target_fps) : target.target_fps;
  }
  if (limit != h.applied_fps_limit) {
    ::SetFramerateLimit(limit);
    h.applied_fps_limit = limit;
    h.window->SetContentFrameRate(limit ? limit : kGuestRefreshHz);
  }
}

using GuestThreadRef = xe::kernel::object_ref<xe::kernel::XThread>;

// Pause worker. Suspends every fiber-backed guest thread through the guest
// scheduler, which parks each at a safepoint before Suspend returns. A pass
// can race a thread being created, so it repeats until one finds no thread it
// has not tried. Host-routine threads refuse a suspend and are not recorded.
// Returns false when the wanted state changed meanwhile or the graphics wiring
// is detached for a relaunch; what was suspended stays in `held`.
// SHORTCUT: threads the host owns (GPU command processor, audio worker, the
// scheduler's dispatch thread) keep running while paused and idle without
// guest work. Ceiling: a thread that never reaches a safepoint keeps
// SuspendThread waiting, so the state stays RUNNING and a later resume request
// waits behind it. Upgrade: a bounded wait with a report to the app when a
// real title shows that case.
bool SuspendGuest(Host& h, std::vector<GuestThreadRef>& held) {
  std::unordered_set<xe::kernel::XThread*> tried;
  while (true) {
    std::vector<GuestThreadRef> threads;
    {
      // Between a relaunch's shutdown and its next launch the kernel is being
      // replaced; nothing is suspended then and the sweep reports incomplete.
      std::lock_guard<std::mutex> sweep(h.sweep_mutex);
      if (!h.emulator || !h.graphics_attached.load(std::memory_order_acquire) ||
          !h.emulator->kernel_state()) {
        return false;
      }
      threads = h.emulator->kernel_state()
                    ->object_table()
                    ->GetObjectsByType<xe::kernel::XThread>(
                        xe::kernel::XObject::Type::Thread);
    }
    bool found_new = false;
    for (auto& thread : threads) {
      if (!tried.insert(thread.get()).second) {
        continue;
      }
      found_new = true;
      if (!h.want_paused.load()) {
        return false;
      }
      if (thread->Suspend() == X_STATUS_SUCCESS) {
        held.push_back(thread);
      }
    }
    if (!found_new) {
      return true;
    }
  }
}

void ResumeGuest(std::vector<GuestThreadRef>& held) {
  for (auto& thread : held) {
    thread->Resume();
  }
  held.clear();
}

// Moves the state toward `want_paused`, one request at a time, always toward
// the latest. The host mutex is never held across a Suspend or Resume, and the
// state changes only from the one this worker expects, so a stop, a failure or
// a finished title is never overwritten.
void PauseWorkerMain(Host* host) {
  Host& h = *host;
  xe::threading::set_name("Host Pause");
  std::vector<GuestThreadRef> held;
  std::unique_lock<std::mutex> lock(h.mutex);
  while (true) {
    h.pause_cv.wait(lock, [&h] {
      return (h.state == XE_HOST_STATE_RUNNING && h.want_paused.load()) ||
             (h.state == XE_HOST_STATE_PAUSED && !h.want_paused.load());
    });
    const bool pausing = h.state == XE_HOST_STATE_RUNNING;
    lock.unlock();
    try {
      if (pausing) {
        SetAudioOutputEnabled(false);
        const bool complete = SuspendGuest(h, held);
        lock.lock();
        if (complete && h.state == XE_HOST_STATE_RUNNING &&
            h.want_paused.load()) {
          h.state = XE_HOST_STATE_PAUSED;
          continue;
        }
        const bool still_running = h.state == XE_HOST_STATE_RUNNING;
        lock.unlock();
        if (still_running) {
          // The wanted state changed while suspending, or the graphics wiring
          // was detached for a relaunch; the sweep starts over when it is back.
          ResumeGuest(held);
          if (!h.want_paused.load()) {
            SetAudioOutputEnabled(true);
          } else {
            std::this_thread::sleep_for(std::chrono::milliseconds(50));
          }
        } else {
          held.clear();
        }
        lock.lock();
      } else {
        ResumeGuest(held);
        if (!h.want_paused.load()) {
          SetAudioOutputEnabled(true);
        }
        lock.lock();
        if (h.state == XE_HOST_STATE_PAUSED) {
          h.state = XE_HOST_STATE_RUNNING;
        }
      }
    } catch (...) {
      XELOGE("The pause worker failed; the request is dropped");
      if (!lock.owns_lock()) {
        lock.lock();
      }
      h.want_paused.store(h.state == XE_HOST_STATE_PAUSED);
    }
  }
}

void UiThreadMain(Host* h, std::promise<void>* ready) {
  xe::threading::set_name("Host UI");
  h->context = new HostAppContext();
  h->window = new HostWindow(*h->context);
  h->window->Open();
  ready->set_value();
  h->context->RunLoop(kTickPeriod, [h] { Tick(*h); });
}

// The upstream config loader ends the process on a TOML it cannot parse, so
// the caller's profile is parsed here first.
bool ValidateToml(const char* text, std::string* error) {
  try {
    (void)toml::parse(std::string_view(text));
    return true;
  } catch (const toml::parse_error& e) {
    *error = "The config profile is not valid TOML: " +
             std::string(e.description()) + " (line " +
             std::to_string(e.source().begin.line) + ")";
    return false;
  }
}

int32_t LaunchChecked(Host& h, const std::string& path,
                      const char* config_toml) {
  {
    // A busy host reports that before it looks at the caller's profile.
    std::lock_guard<std::mutex> lock(h.mutex);
    if (h.state != XE_HOST_STATE_IDLE && h.state != XE_HOST_STATE_FAILED) {
      return XE_STATUS_ALREADY_INITIALIZED;
    }
  }
  std::string toml_error;
  if (config_toml && !ValidateToml(config_toml, &toml_error)) {
    SetError(h, toml_error);
    return XE_STATUS_INVALID_ARG;
  }
  {
    std::lock_guard<std::mutex> lock(h.mutex);
    if (h.state != XE_HOST_STATE_IDLE && h.state != XE_HOST_STATE_FAILED) {
      return XE_STATUS_ALREADY_INITIALIZED;
    }
    h.state = XE_HOST_STATE_BOOTING;
    h.error.clear();
  }
  // The previous attempt, if any, has published its result and is returning.
  if (h.emulator_thread.joinable()) {
    h.emulator_thread.join();
  }

  if (config_toml) {
    std::ofstream file(h.storage_root / "xenia-edge.config.toml",
                       std::ios::binary | std::ios::trunc);
    file.write(config_toml,
               static_cast<std::streamsize>(std::strlen(config_toml)));
    file.close();
    if (!file) {
      Fail(h, "Cannot write the config file");
      return XE_STATUS_IO_ERROR;
    }
  }
  h.emulator_thread =
      std::thread(EmulatorMain, &h, path, config_toml && h.config_loaded);
  return XE_STATUS_OK;
}

int32_t StartLocked(Host& h, const char* storage_root, const char* cache_root) {
  h.storage_root = std::filesystem::absolute(storage_root);
  h.content_root = h.storage_root / "content";
  h.cache_root = std::filesystem::absolute(cache_root);
  for (const auto& dir : {h.storage_root, h.content_root, h.cache_root}) {
    std::error_code ec;
    std::filesystem::create_directories(dir, ec);
    if (ec) {
      SetError(h, "Cannot create " + dir.string() + ": " + ec.message());
      return XE_STATUS_IO_ERROR;
    }
  }

  xe::InitializeAndroidAppFromMainThread(android_get_device_api_level(),
                                         nullptr, nullptr, nullptr);

  std::promise<void> ready;
  h.ui_thread = std::thread(UiThreadMain, &h, &ready);
  ready.get_future().wait();
  h.pause_thread = std::thread(PauseWorkerMain, &h);
  h.started.store(true);
  return XE_STATUS_OK;
}

}  // namespace
}  // namespace fold7

using fold7::H;
using fold7::Host;

extern "C" {

int32_t xe_host_is_linked(void) { return 1; }

int32_t xe_host_start(const char* storage_root, const char* cache_root) {
  if (!storage_root || !*storage_root || !cache_root || !*cache_root) {
    return XE_STATUS_INVALID_ARG;
  }
  Host& h = H();
  std::lock_guard<std::mutex> start_lock(h.start_mutex);
  if (h.started.load()) {
    return XE_STATUS_OK;
  }
  try {
    return fold7::StartLocked(h, storage_root, cache_root);
  } catch (const std::exception& e) {
    fold7::SetError(h, std::string("Host start failed: ") + e.what());
  } catch (...) {
    fold7::SetError(h, "Host start failed with an unknown exception");
  }
  return XE_STATUS_INTERNAL_ERROR;
}

int32_t xe_host_set_surface(void* native_window, uint32_t width_px,
                            uint32_t height_px) {
  Host& h = H();
  if (!h.started.load()) {
    return XE_STATUS_NOT_INITIALIZED;
  }
  auto* window = static_cast<ANativeWindow*>(native_window);
  const bool applied = h.context->CallInUIThreadSynchronous(
      [&h, window, width_px, height_px] {
        h.window->SetNativeWindow(window, width_px, height_px);
      });
  return applied ? XE_STATUS_OK : XE_STATUS_INTERNAL_ERROR;
}

int32_t xe_host_launch(const char* host_path, const char* config_toml) {
  if (!host_path || !*host_path) {
    return XE_STATUS_INVALID_ARG;
  }
  Host& h = H();
  if (!h.started.load()) {
    return XE_STATUS_NOT_INITIALIZED;
  }
  const bool has_toml = config_toml && *config_toml;
  const std::string path = host_path;
  try {
    return fold7::LaunchChecked(h, path, has_toml ? config_toml : nullptr);
  } catch (const std::exception& e) {
    fold7::Fail(h, std::string("Launch failed: ") + e.what());
  } catch (...) {
    fold7::Fail(h, "Launch failed with an unknown exception");
  }
  return XE_STATUS_INTERNAL_ERROR;
}

int32_t xe_host_set_paused(uint8_t paused) {
  Host& h = H();
  {
    std::lock_guard<std::mutex> lock(h.mutex);
    if (h.state != XE_HOST_STATE_RUNNING && h.state != XE_HOST_STATE_PAUSED) {
      return XE_STATUS_NOT_INITIALIZED;
    }
    h.want_paused.store(paused != 0);
  }
  // The worker mutes output first and parks the guest; the caller never waits
  // on the audio stream lock.
  h.pause_cv.notify_one();
  return XE_STATUS_OK;
}

int32_t xe_host_stop(void) {
  Host& h = H();
  bool started;
  {
    std::lock_guard<std::mutex> lock(h.mutex);
    started = h.guest_started;
    if (h.state == XE_HOST_STATE_BOOTING || h.state == XE_HOST_STATE_RUNNING ||
        h.state == XE_HOST_STATE_PAUSED) {
      h.state = XE_HOST_STATE_STOPPING;
    }
  }
  if (!started) {
    // Nothing reached the guest. A launch still in progress sees the request
    // and backs out on its own.
    return XE_STATUS_OK;
  }
  fold7::SetAudioOutputEnabled(false);
  fold7::StopThermal();
  fold7::DetachPresenterSynchronous(h);
  return XE_STATUS_RESTART_REQUIRED;
}

int32_t xe_host_get_stats(XeHostStats* out_stats) {
  if (!out_stats) {
    return XE_STATUS_INVALID_ARG;
  }
  Host& h = H();
  *out_stats = XeHostStats{};
  out_stats->frame_count = h.frame_count.load();
  out_stats->fps_milli = h.fps_milli.load();
  out_stats->title_id = h.title_id.load();
  std::lock_guard<std::mutex> lock(h.mutex);
  out_stats->state = h.state;
  return XE_STATUS_OK;
}

size_t xe_host_last_error(char* out_utf8, size_t cap) {
  Host& h = H();
  std::lock_guard<std::mutex> lock(h.mutex);
  if (out_utf8 && cap > 0) {
    const size_t n = std::min(h.error.size(), cap - 1);
    std::memcpy(out_utf8, h.error.data(), n);
    out_utf8[n] = '\0';
  }
  return h.error.size();
}

}  // extern "C"
