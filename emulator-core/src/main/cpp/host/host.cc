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
#include <cstdint>
#include <cstring>
#include <exception>
#include <filesystem>
#include <fstream>
#include <future>
#include <memory>
#include <mutex>
#include <string>
#include <system_error>
#include <thread>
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
#include "xenia/ui/presenter.h"
#include "xenia_android_ffi.h"
#include "xenia_host.h"

namespace fold7 {

using xe::X_STATUS;

namespace {

constexpr std::chrono::milliseconds kTickPeriod(500);
// SHORTCUT: upstream has no pause API, so pausing slows the guest clock to
// 1/32 speed and mutes audio. The guest keeps running (CPU stays busy) and
// resumes within about a second. Ceiling: not a freeze, and a no-op when the
// clock_no_scaling cvar is set. Upgrade: a real suspend of guest threads once
// upstream offers one.
constexpr double kPausedTimeScalar = 1.0 / 32.0;

struct Host {
  // Set once by xe_host_start, before the UI thread exists.
  std::filesystem::path storage_root;
  std::filesystem::path content_root;
  std::filesystem::path cache_root;
  std::mutex start_mutex;
  bool started = false;

  // Created on and owned by the UI thread for the life of the process; never
  // destroyed because the title's threads outlive any orderly teardown.
  HostAppContext* context = nullptr;
  HostWindow* window = nullptr;
  std::thread ui_thread;

  // Lifecycle. `guest_started` becomes true just before LaunchPath and means
  // the process has to be restarted before the next launch.
  std::mutex mutex;
  uint8_t state = XE_HOST_STATE_IDLE;
  bool guest_started = false;
  std::string error;
  double running_time_scalar = 1.0;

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

void Fail(Host& h, const std::string& message) {
  XELOGE("{}", message);
  std::lock_guard<std::mutex> lock(h.mutex);
  h.error = message;
  if (h.state == XE_HOST_STATE_BOOTING) {
    h.state = XE_HOST_STATE_FAILED;
  }
}

std::string WithStatus(const char* what, X_STATUS status) {
  char buffer[96];
  std::snprintf(buffer, sizeof(buffer), "%s (status %08X)", what,
                static_cast<unsigned>(status));
  return buffer;
}

void DetachPresenterSynchronous(Host& h) {
  if (!h.context) {
    return;
  }
  h.context->CallInUIThreadSynchronous([&h] { h.window->SetPresenter(nullptr); });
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

// Called on a guest thread when the title asks to leave. Returning true keeps
// upstream from calling std::quick_exit; the guest thread then parks and the
// app restarts the process.
bool OnTitleExit(Host& h) {
  {
    std::lock_guard<std::mutex> lock(h.mutex);
    if (h.guest_started && h.state != XE_HOST_STATE_STOPPING) {
      h.state = XE_HOST_STATE_STOPPING;
      h.error = "The title exited";
    }
  }
  SetAudioOutputEnabled(false);
  h.context->CallInUIThreadDeferred([&h] { h.window->SetPresenter(nullptr); });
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
  std::lock_guard<std::mutex> lock(h.mutex);
  if (h.state == XE_HOST_STATE_STOPPING && !h.guest_started) {
    h.state = XE_HOST_STATE_IDLE;
  }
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
    xe::arm64::InitFeatureFlags();
    h.emulator = std::make_unique<xe::Emulator>("", h.storage_root,
                                                h.content_root, h.cache_root);
    h.emulator->set_on_exit_to_dashboard([&h] { return OnTitleExit(h); });
    h.emulator->set_on_power_off([&h] { return OnTitleExit(h); });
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
    const X_STATUS status = emulator.Setup(
        h.window, nullptr, true,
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
    Fail(h, "The graphics system has no presenter");
    return;
  }
  h.context->CallInUIThreadSynchronous(
      [&h, presenter] { h.window->SetPresenter(presenter); });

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
    h.applied_fps_limit = 0;
  });

  const X_STATUS launch_status = emulator.LaunchPath(path);
  if (XFAILED(launch_status)) {
    // Whatever of the title loaded goes, as upstream does after a failed
    // launch, so the next launch starts from a clean emulator.
    std::string message = WithStatus("Launching the title failed", launch_status);
    const std::string missing = emulator.TakeMissingXeFuFile();
    if (!missing.empty()) {
      message += ", missing system file " + missing;
    }
    DetachPresenterSynchronous(h);
    emulator.ResetTitle();
    XELOGE("{}", message);
    std::lock_guard<std::mutex> lock(h.mutex);
    h.error = message;
    if (h.state == XE_HOST_STATE_BOOTING) {
      h.state = XE_HOST_STATE_FAILED;
      h.guest_started = false;
    }
    return;
  }

  h.title_id.store(emulator.title_id());
  std::lock_guard<std::mutex> lock(h.mutex);
  if (h.state == XE_HOST_STATE_BOOTING) {
    h.state = XE_HOST_STATE_RUNNING;
    h.error.clear();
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
  if (state != XE_HOST_STATE_RUNNING || !h.emulator ||
      !h.emulator->graphics_system()) {
    return;
  }

  float headroom = 0.0f;
  xe_adpf_ndk_poll_headroom(&headroom);

  const float fps = h.emulator->graphics_system()->GetFramesPerSecond();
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
  if (xe_rt_on_frame_presented(&metrics, &target) == XE_STATUS_OK &&
      target.target_fps != 0 && target.target_fps != h.applied_fps_limit) {
    ::SetFramerateLimit(target.target_fps);
    h.applied_fps_limit = target.target_fps;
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
  if (h.started) {
    return XE_STATUS_OK;
  }

  h.storage_root = std::filesystem::absolute(storage_root);
  h.content_root = h.storage_root / "content";
  h.cache_root = std::filesystem::absolute(cache_root);
  for (const auto& dir : {h.storage_root, h.content_root, h.cache_root}) {
    std::error_code ec;
    std::filesystem::create_directories(dir, ec);
    if (ec) {
      fold7::SetError(h, "Cannot create " + dir.string() + ": " + ec.message());
      return XE_STATUS_IO_ERROR;
    }
  }

  xe::InitializeAndroidAppFromMainThread(android_get_device_api_level(),
                                         nullptr, nullptr, nullptr);

  std::promise<void> ready;
  h.ui_thread = std::thread(fold7::UiThreadMain, &h, &ready);
  ready.get_future().wait();
  h.started = true;
  return XE_STATUS_OK;
}

int32_t xe_host_set_surface(void* native_window, uint32_t width_px,
                            uint32_t height_px) {
  Host& h = H();
  if (!h.started) {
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
  if (!h.started) {
    return XE_STATUS_NOT_INITIALIZED;
  }
  const bool has_toml = config_toml && *config_toml;
  const std::string path = host_path;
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

  if (has_toml) {
    std::ofstream file(h.storage_root / "xenia-edge.config.toml",
                       std::ios::binary | std::ios::trunc);
    file.write(config_toml, static_cast<std::streamsize>(std::strlen(config_toml)));
    file.close();
    if (!file) {
      fold7::SetError(h, "Cannot write the config file");
      std::lock_guard<std::mutex> lock(h.mutex);
      h.state = XE_HOST_STATE_FAILED;
      return XE_STATUS_IO_ERROR;
    }
  }
  h.emulator_thread =
      std::thread(fold7::EmulatorMain, &h, path, has_toml && h.config_loaded);
  return XE_STATUS_OK;
}

int32_t xe_host_set_paused(uint8_t paused) {
  Host& h = H();
  std::lock_guard<std::mutex> lock(h.mutex);
  if (h.state != XE_HOST_STATE_RUNNING && h.state != XE_HOST_STATE_PAUSED) {
    return XE_STATUS_NOT_INITIALIZED;
  }
  const bool want_paused = paused != 0;
  if (want_paused == (h.state == XE_HOST_STATE_PAUSED)) {
    return XE_STATUS_OK;
  }
  if (want_paused) {
    h.running_time_scalar = xe::Clock::guest_time_scalar();
    xe::Clock::set_guest_time_scalar(fold7::kPausedTimeScalar);
    fold7::SetAudioOutputEnabled(false);
    h.state = XE_HOST_STATE_PAUSED;
  } else {
    xe::Clock::set_guest_time_scalar(h.running_time_scalar);
    fold7::SetAudioOutputEnabled(true);
    h.state = XE_HOST_STATE_RUNNING;
  }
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
