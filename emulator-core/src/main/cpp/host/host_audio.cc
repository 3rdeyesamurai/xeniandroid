#include "host_audio.h"

#include <algorithm>
#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstdint>
#include <deque>
#include <mutex>
#include <thread>

#include "xenia/apu/apu_flags.h"
#include "xenia/apu/audio_driver.h"
#include "xenia/base/assert.h"
#include "xenia/base/logging.h"
#include "xenia/apu/conversion.h"
#include "xenia/apu/pacing_audio_driver.h"
#include "xenia_android_ffi.h"

namespace fold7 {
namespace {

using xe::apu::AudioDriver;

// The Rust pipeline is one global stream, so one client drives it.
// SHORTCUT: further render clients (a title opens at most one in practice) get
// a silent paced driver. Ceiling: a title with two simultaneous render clients
// loses the second. Upgrade: mix clients into one ring when a title needs it.
std::atomic<bool> g_stream_claimed{false};
std::atomic<bool> g_stream_live{false};
std::atomic<bool> g_output_enabled{true};
std::atomic<bool> g_needs_restart{false};
// Serialises every AAudio stream open, close and restart decision, which the
// emulator thread, the guest audio worker, the UI thread and the pause worker
// all reach. Never held in the AAudio callback.
std::mutex g_stream_mutex;

constexpr uint32_t kSampleRate = AudioDriver::kFrameFrequencyDefault;
constexpr uint32_t kChannels = AudioDriver::kFrameChannelsDefault;
constexpr uint32_t kFrameSamples = AudioDriver::kChannelSamplesDefault;
// The guest frame period, 16000/3 us, used when the output makes no progress.
constexpr std::chrono::microseconds kGuestFramePeriod(5333);
constexpr std::chrono::milliseconds kStallThreshold(100);
constexpr std::chrono::milliseconds kPacingPoll(2);

class RustAudioDriver final : public AudioDriver {
 public:
  RustAudioDriver(xe::threading::Semaphore* semaphore,
                  uint32_t ring_capacity_frames)
      : semaphore_(semaphore), ring_capacity_frames_(ring_capacity_frames) {}
  ~RustAudioDriver() override { Shutdown(); }

  bool Initialize() override {
    const XeAudioConfig cfg{kSampleRate, kChannels, ring_capacity_frames_,
                            16000u, 3u};
    if (xe_audio_init(&cfg) != XE_STATUS_OK) {
      XELOGE("Rust audio engine init failed");
      return false;
    }
    initialized_ = true;
    pacing_thread_ = std::thread([this] { PacingLoop(); });
    std::lock_guard<std::mutex> stream_lock(g_stream_mutex);
    g_stream_live.store(true, std::memory_order_release);
    // A disabled output (paused) stays stopped until SetAudioOutputEnabled
    // turns it on.
    if (g_output_enabled.load(std::memory_order_acquire) &&
        xe_aaudio_start(kSampleRate, kChannels) != XE_STATUS_OK) {
      // The 500 ms tick keeps retrying; the guest is paced by the wall clock
      // meanwhile.
      XELOGW("AAudio stream did not start; retrying from the host tick");
      g_needs_restart.store(true, std::memory_order_release);
    }
    return true;
  }

  void Shutdown() override {
    if (!initialized_) {
      return;
    }
    initialized_ = false;
    {
      std::lock_guard<std::mutex> stream_lock(g_stream_mutex);
      g_stream_live.store(false, std::memory_order_release);
    }
    {
      std::lock_guard<std::mutex> lock(mutex_);
      stop_ = true;
    }
    cv_.notify_all();
    if (pacing_thread_.joinable()) {
      pacing_thread_.join();
    }
    {
      std::lock_guard<std::mutex> stream_lock(g_stream_mutex);
      xe_aaudio_stop();
    }
    xe_audio_shutdown();
    g_stream_claimed.store(false, std::memory_order_release);
  }

  void SubmitFrame(float* samples) override {
    if (!initialized_ || !samples) {
      return;
    }
    uint32_t written = 0;
    if (g_output_enabled.load(std::memory_order_acquire)) {
      thread_local float pcm[kFrameSamplesMax];
      xe::apu::conversion::sequential_6_BE_to_interleaved_6_LE(
          pcm, samples, kFrameSamples);
      ApplyVolume();
      const int32_t rc = xe_audio_submit_f32(pcm, kFrameSamples, &written);
      if (rc == XE_STATUS_AUDIO_STREAM_DISCONNECTED) {
        g_needs_restart.store(true, std::memory_order_release);
      }
    }
    // A frame the output did not take is released as soon as the frames ahead
    // of it are, so it never holds a queue slot.
    std::lock_guard<std::mutex> lock(mutex_);
    accepted_frames_ += written;
    pending_end_.push_back(accepted_frames_);
  }

  void SetVolume(float volume) override {
    driver_volume_.store(volume, std::memory_order_relaxed);
    ApplyVolume();
  }

 private:
  void ApplyVolume() {
    const uint32_t master = std::min<uint32_t>(cvars::volume, 100);
    const float volume =
        driver_volume_.load(std::memory_order_relaxed) * (master / 100.0f);
    if (volume != applied_volume_.exchange(volume, std::memory_order_relaxed)) {
      xe_audio_set_volume(volume);
    }
  }

  // Releases one semaphore count per guest frame the output has consumed.
  // Never runs in the AAudio callback.
  void PacingLoop() {
    using Clock = std::chrono::steady_clock;
    uint64_t last_rendered = 0;
    auto last_progress = Clock::now();
    auto next_forced = Clock::time_point{};
    std::unique_lock<std::mutex> lock(mutex_);
    while (!stop_) {
      cv_.wait_for(lock, kPacingPoll);
      if (stop_) {
        break;
      }
      lock.unlock();
      uint64_t submitted = 0;
      uint64_t rendered = 0;
      const bool have_position =
          xe_audio_get_position(&submitted, &rendered) == XE_STATUS_OK;
      lock.lock();

      const auto now = Clock::now();
      if (have_position && rendered != last_rendered) {
        last_rendered = rendered;
        last_progress = now;
      }
      int releases = 0;
      if (have_position) {
        while (!pending_end_.empty() && pending_end_.front() <= rendered) {
          pending_end_.pop_front();
          ++releases;
        }
      }
      // With the output stalled (paused, disconnected, not yet started) the
      // guest follows the wall clock instead, so its audio worker never waits
      // on a stream that is not running.
      if (releases == 0 && !pending_end_.empty() &&
          now - last_progress > kStallThreshold && now >= next_forced) {
        pending_end_.pop_front();
        ++releases;
        next_forced = now + kGuestFramePeriod;
      }
      if (releases) {
        lock.unlock();
        for (int i = 0; i < releases; ++i) {
          semaphore_->Release(1, nullptr);
        }
        lock.lock();
      }
    }
  }

  xe::threading::Semaphore* semaphore_;
  const uint32_t ring_capacity_frames_;
  bool initialized_ = false;
  std::atomic<float> driver_volume_{1.0f};
  std::atomic<float> applied_volume_{-1.0f};

  std::mutex mutex_;
  std::condition_variable cv_;
  bool stop_ = false;
  // Frames the ring accepted since Initialize, and for each submitted guest
  // frame the value of that count when it was submitted.
  uint64_t accepted_frames_ = 0;
  std::deque<uint64_t> pending_end_;
  std::thread pacing_thread_;
};

}  // namespace

X_STATUS RustAudioSystem::CreateDriver(size_t /*index*/,
                                       xe::threading::Semaphore* semaphore,
                                       AudioDriver** out_driver) {
  assert_not_null(out_driver);
  if (g_stream_claimed.exchange(true, std::memory_order_acq_rel)) {
    auto silent = std::make_unique<xe::apu::PacingAudioDriver>(semaphore);
    if (!silent->Initialize()) {
      return X_STATUS_UNSUCCESSFUL;
    }
    *out_driver = silent.release();
    return X_STATUS_SUCCESS;
  }
  // The ring holds every frame the semaphore lets the guest queue, plus the
  // two frames the worker may submit while a release is in flight.
  const uint32_t ring_frames =
      uint32_t(queued_frames_ + 2) * AudioDriver::kChannelSamplesDefault;
  auto driver = std::make_unique<RustAudioDriver>(semaphore, ring_frames);
  if (!driver->Initialize()) {
    g_stream_claimed.store(false, std::memory_order_release);
    return X_STATUS_UNSUCCESSFUL;
  }
  *out_driver = driver.release();
  return X_STATUS_SUCCESS;
}

AudioDriver* RustAudioSystem::CreateDriver(xe::threading::Semaphore* semaphore,
                                           uint32_t frequency,
                                           uint32_t channels,
                                           bool /*need_format_conversion*/) {
  // SHORTCUT: media-player (XMP) audio is discarded and only paced. Ceiling:
  // no music from dashboard-style titles. Upgrade: a second ring and stream.
  if (!channels || channels > AudioDriver::kFrameSamplesMax) {
    return nullptr;
  }
  return new xe::apu::PacingAudioDriver(
      semaphore, frequency, AudioDriver::kFrameSamplesMax / channels);
}

void SetAudioOutputEnabled(bool enabled) {
  std::lock_guard<std::mutex> stream_lock(g_stream_mutex);
  g_output_enabled.store(enabled, std::memory_order_release);
  if (!g_stream_live.load(std::memory_order_acquire)) {
    return;
  }
  if (!enabled) {
    xe_aaudio_stop();
  } else if (xe_aaudio_start(kSampleRate, kChannels) != XE_STATUS_OK) {
    g_needs_restart.store(true, std::memory_order_release);
  }
}

void AudioTick() {
  std::lock_guard<std::mutex> stream_lock(g_stream_mutex);
  if (!g_stream_live.load(std::memory_order_acquire) ||
      !g_output_enabled.load(std::memory_order_acquire)) {
    return;
  }
  if (g_needs_restart.exchange(false, std::memory_order_acq_rel) &&
      xe_aaudio_start(kSampleRate, kChannels) != XE_STATUS_OK) {
    g_needs_restart.store(true, std::memory_order_release);
  }
}

}  // namespace fold7
