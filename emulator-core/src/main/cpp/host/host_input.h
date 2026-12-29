#pragma once

// Gamepad driver backed by the Rust input pipeline (xe_input_*). It owns no
// device: every player slot reads the state the app pushed for that player.

#include <array>
#include <cstdint>
#include <mutex>
#include <vector>

#include "xenia/hid/input.h"
#include "xenia/hid/input_driver.h"

namespace fold7 {

using xe::X_RESULT;
using xe::X_STATUS;
using xe::hid::X_INPUT_CAPABILITIES;
using xe::hid::X_INPUT_KEYSTROKE;
using xe::hid::X_INPUT_STATE;
using xe::hid::X_INPUT_VIBRATION;

class AndroidInputDriver final : public xe::hid::InputDriver {
 public:
  static constexpr uint32_t kPlayerCount = 4;

  // The window is only handed to the base class; this driver never uses it.
  explicit AndroidInputDriver(xe::ui::Window* window)
      : InputDriver(window, 0) {}

  X_STATUS Setup() override { return X_STATUS_SUCCESS; }

  X_RESULT GetCapabilities(uint32_t user_index, uint32_t flags,
                           X_INPUT_CAPABILITIES* out_caps) override;
  X_RESULT GetState(uint32_t user_index, X_INPUT_STATE* out_state) override;
  X_RESULT SetState(uint32_t user_index, X_INPUT_VIBRATION* vibration) override;
  X_RESULT GetKeystroke(uint32_t user_index, uint32_t flags,
                        X_INPUT_KEYSTROKE* out_keystroke) override;
  xe::hid::InputType GetInputType() const override {
    return xe::hid::InputType::Controller;
  }
  std::vector<xe::hid::InputDeviceInfo> EnumerateDevices() override;

 private:
  static bool IsConnected(uint32_t user_index);

  struct Player {
    xe::hid::X_INPUT_GAMEPAD last_pad{};
    uint32_t packet_number = 0;
    bool has_last = false;
  };

  std::mutex mutex_;
  std::array<Player, kPlayerCount> players_;
};

}  // namespace fold7
