#pragma once

// Guest audio output through the Rust audio pipeline and the AAudio bridge.

#include <memory>
#include <string>

#include "xenia/apu/audio_system.h"

namespace fold7 {

using xe::X_STATUS;

class RustAudioSystem final : public xe::apu::AudioSystem {
 public:
  explicit RustAudioSystem(xe::cpu::Processor* processor)
      : AudioSystem(processor) {}

  std::string name() const override { return "Rust AAudio"; }

  X_STATUS CreateDriver(size_t index, xe::threading::Semaphore* semaphore,
                        xe::apu::AudioDriver** out_driver) override;
  xe::apu::AudioDriver* CreateDriver(xe::threading::Semaphore* semaphore,
                                     uint32_t frequency, uint32_t channels,
                                     bool need_format_conversion) override;
};

// Any thread. Off drops submitted frames and stops the AAudio stream; on
// restarts the stream.
void SetAudioOutputEnabled(bool enabled);

// UI thread, every 500 ms: restarts the AAudio stream after a disconnect.
void AudioTick();

}  // namespace fold7
