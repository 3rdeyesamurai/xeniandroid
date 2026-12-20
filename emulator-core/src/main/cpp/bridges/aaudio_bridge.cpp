#include <aaudio/AAudio.h>

#include <atomic>
#include <cstring>
#include <mutex>

#include "xenia_android_ffi.h"

namespace {

std::mutex g_audio_mu;
AAudioStream* g_stream = nullptr;
std::atomic<bool> g_disconnected{false};

aaudio_data_callback_result_t on_audio_data(AAudioStream* /*stream*/,
                                            void* /*user_data*/,
                                            void* audio_data,
                                            int32_t num_frames) {
  if (!audio_data || num_frames <= 0) return AAUDIO_CALLBACK_RESULT_CONTINUE;
  auto* out = static_cast<float*>(audio_data);
  if (xe_audio_render_stereo_f32(out, static_cast<uint32_t>(num_frames)) !=
      XE_STATUS_OK) {
    std::memset(out, 0, static_cast<size_t>(num_frames) * 2 * sizeof(float));
  }
  return AAUDIO_CALLBACK_RESULT_CONTINUE;
}

void on_audio_error(AAudioStream* /*stream*/, void* /*user_data*/,
                    aaudio_result_t /*error*/) {
  g_disconnected.store(true, std::memory_order_release);
  xe_audio_mark_disconnected();
}

aaudio_result_t open_stream_with_mode(uint32_t sample_rate_hz,
                                      uint32_t channels,
                                      aaudio_sharing_mode_t sharing_mode,
                                      AAudioStream** out_stream) {
  AAudioStreamBuilder* builder = nullptr;
  aaudio_result_t r = AAudio_createStreamBuilder(&builder);
  if (r != AAUDIO_OK || !builder) return r;

  AAudioStreamBuilder_setDirection(builder, AAUDIO_DIRECTION_OUTPUT);
  AAudioStreamBuilder_setSampleRate(builder, static_cast<int32_t>(sample_rate_hz));
  AAudioStreamBuilder_setChannelCount(builder, static_cast<int32_t>(channels));
  AAudioStreamBuilder_setFormat(builder, AAUDIO_FORMAT_PCM_FLOAT);
  AAudioStreamBuilder_setSharingMode(builder, sharing_mode);
  AAudioStreamBuilder_setPerformanceMode(builder,
                                         AAUDIO_PERFORMANCE_MODE_LOW_LATENCY);
  AAudioStreamBuilder_setDataCallback(builder, on_audio_data, nullptr);
  AAudioStreamBuilder_setErrorCallback(builder, on_audio_error, nullptr);

  r = AAudioStreamBuilder_openStream(builder, out_stream);
  AAudioStreamBuilder_delete(builder);
  return r;
}

}  // namespace

extern "C" int32_t xe_aaudio_start(uint32_t sample_rate_hz, uint32_t channels) {
  if (sample_rate_hz == 0 || (channels != 2 && channels != 6)) {
    return XE_STATUS_INVALID_ARG;
  }
  std::lock_guard<std::mutex> lock(g_audio_mu);
  if (g_stream) {
    AAudioStream_requestStop(g_stream);
    AAudioStream_close(g_stream);
    g_stream = nullptr;
  }

  // Try EXCLUSIVE + LOW_LATENCY first; gracefully fall back to SHARED.
  AAudioStream* stream = nullptr;
  aaudio_result_t r = open_stream_with_mode(
      sample_rate_hz, 2, AAUDIO_SHARING_MODE_EXCLUSIVE, &stream);
  if (r != AAUDIO_OK || !stream) {
    r = open_stream_with_mode(sample_rate_hz, 2, AAUDIO_SHARING_MODE_SHARED,
                              &stream);
    if (r != AAUDIO_OK || !stream) {
      xe_audio_mark_disconnected();
      return XE_STATUS_AUDIO_STREAM_DISCONNECTED;
    }
  }

  r = AAudioStream_requestStart(stream);
  if (r != AAUDIO_OK) {
    AAudioStream_close(stream);
    xe_audio_mark_disconnected();
    return XE_STATUS_AUDIO_STREAM_DISCONNECTED;
  }

  g_stream = stream;
  g_disconnected.store(false, std::memory_order_release);
  const uint8_t is_excl =
      AAudioStream_getSharingMode(stream) == AAUDIO_SHARING_MODE_EXCLUSIVE ? 1 : 0;
  const uint8_t is_ll =
      AAudioStream_getPerformanceMode(stream) ==
              AAUDIO_PERFORMANCE_MODE_LOW_LATENCY
          ? 1
          : 0;
  xe_audio_mark_rebuilt(is_excl, is_ll);
  return XE_STATUS_OK;
}

extern "C" int32_t xe_aaudio_stop(void) {
  std::lock_guard<std::mutex> lock(g_audio_mu);
  if (g_stream) {
    AAudioStream_requestStop(g_stream);
    AAudioStream_close(g_stream);
    g_stream = nullptr;
  }
  return XE_STATUS_OK;
}
