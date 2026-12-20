#include "host_input.h"

#include <cstring>
#include <string>

#include "xenia_android_ffi.h"

namespace fold7 {

bool AndroidInputDriver::IsConnected(uint32_t user_index) {
  return user_index < kPlayerCount &&
         (xe_input_connected_mask() & (1u << user_index)) != 0;
}

X_RESULT AndroidInputDriver::GetCapabilities(uint32_t user_index,
                                             uint32_t /*flags*/,
                                             X_INPUT_CAPABILITIES* out_caps) {
  if (user_index >= kPlayerCount || !out_caps) {
    return X_ERROR_BAD_ARGUMENTS;
  }
  if (!IsConnected(user_index)) {
    return X_ERROR_DEVICE_NOT_CONNECTED;
  }
  // The same standard gamepad the SDL driver reports.
  X_INPUT_CAPABILITIES caps{};
  caps.type = xe::hid::XINPUT_DEVTYPE_GAMEPAD;
  caps.sub_type = xe::hid::XINPUT_DEVSUBTYPE_GAMEPAD;
  caps.flags = 0;
  caps.gamepad.buttons = 0xF3FF | xe::hid::X_INPUT_GAMEPAD_GUIDE;
  caps.gamepad.left_trigger = 0xFF;
  caps.gamepad.right_trigger = 0xFF;
  caps.gamepad.thumb_lx = static_cast<int16_t>(0xFFFFu);
  caps.gamepad.thumb_ly = static_cast<int16_t>(0xFFFFu);
  caps.gamepad.thumb_rx = static_cast<int16_t>(0xFFFFu);
  caps.gamepad.thumb_ry = static_cast<int16_t>(0xFFFFu);
  caps.vibration.left_motor_speed = 0xFFFFu;
  caps.vibration.right_motor_speed = 0xFFFFu;
  std::memcpy(static_cast<void*>(out_caps), static_cast<const void*>(&caps),
              sizeof(caps));
  return X_ERROR_SUCCESS;
}

X_RESULT AndroidInputDriver::GetState(uint32_t user_index,
                                      X_INPUT_STATE* out_state) {
  if (user_index >= kPlayerCount || !out_state) {
    return X_ERROR_BAD_ARGUMENTS;
  }
  if (!IsConnected(user_index)) {
    return X_ERROR_DEVICE_NOT_CONNECTED;
  }
  XeGamepadState raw{};
  if (xe_input_poll_state(user_index, &raw) != XE_STATUS_OK) {
    return X_ERROR_DEVICE_NOT_CONNECTED;
  }

  // The be<> members take host values and store them big-endian.
  xe::hid::X_INPUT_GAMEPAD pad{};
  pad.buttons = static_cast<uint16_t>(raw.buttons_mask & 0xFFFFu);
  pad.left_trigger = raw.left_trigger;
  pad.right_trigger = raw.right_trigger;
  pad.thumb_lx = raw.thumb_lx;
  pad.thumb_ly = raw.thumb_ly;
  pad.thumb_rx = raw.thumb_rx;
  pad.thumb_ry = raw.thumb_ry;

  uint32_t packet_number;
  {
    std::lock_guard<std::mutex> lock(mutex_);
    Player& player = players_[user_index];
    if (!player.has_last ||
        std::memcmp(static_cast<const void*>(&pad),
                    static_cast<const void*>(&player.last_pad),
                    sizeof(pad)) != 0) {
      player.last_pad = pad;
      player.has_last = true;
      ++player.packet_number;
    }
    packet_number = player.packet_number;
  }
  out_state->packet_number = packet_number;
  out_state->gamepad = pad;
  return X_ERROR_SUCCESS;
}

X_RESULT AndroidInputDriver::SetState(uint32_t user_index,
                                      X_INPUT_VIBRATION* /*vibration*/) {
  if (user_index >= kPlayerCount) {
    return X_ERROR_BAD_ARGUMENTS;
  }
  // No vibration path exists on the host side; the title is told it worked.
  return IsConnected(user_index) ? X_ERROR_SUCCESS
                                 : X_ERROR_DEVICE_NOT_CONNECTED;
}

X_RESULT AndroidInputDriver::GetKeystroke(uint32_t user_index,
                                          uint32_t /*flags*/,
                                          X_INPUT_KEYSTROKE* out_keystroke) {
  if (!out_keystroke) {
    return X_ERROR_BAD_ARGUMENTS;
  }
  if (user_index == xe::XUserIndexAny) {
    return xe_input_connected_mask() != 0 ? X_ERROR_EMPTY
                                          : X_ERROR_DEVICE_NOT_CONNECTED;
  }
  if (user_index >= kPlayerCount) {
    return X_ERROR_BAD_ARGUMENTS;
  }
  // Titles read the pad through GetState; no keystrokes are synthesized.
  return IsConnected(user_index) ? X_ERROR_EMPTY
                                 : X_ERROR_DEVICE_NOT_CONNECTED;
}

std::vector<xe::hid::InputDeviceInfo> AndroidInputDriver::EnumerateDevices() {
  // Every player slot is a permanent device. Whether a player is present is
  // decided per call by xe_input_connected_mask, so slot bindings never churn.
  std::vector<xe::hid::InputDeviceInfo> devices;
  for (uint32_t i = 0; i < kPlayerCount; ++i) {
    xe::hid::InputDeviceInfo info{};
    info.driver_slot = static_cast<uint8_t>(i);
    info.stable_id = "android-p" + std::to_string(i);
    info.display_name = "Android gamepad " + std::to_string(i + 1);
    info.subtype = xe::hid::XINPUT_DEVSUBTYPE_GAMEPAD;
    info.preferred_slot = static_cast<int8_t>(i);
    info.auto_bind = true;
    devices.push_back(std::move(info));
  }
  return devices;
}

}  // namespace fold7
