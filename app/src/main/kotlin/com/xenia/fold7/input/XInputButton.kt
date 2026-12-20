package com.xenia.fold7.input

import android.view.KeyEvent

/** XInput button bitmask values (media-and-io.md `XeGamepadState.buttons_mask`) with their default Android key codes. */
enum class XInputButton(val mask: Int, val label: String, val defaultKeyCode: Int) {
    DpadUp(0x0001, "D-pad Up", KeyEvent.KEYCODE_DPAD_UP),
    DpadDown(0x0002, "D-pad Down", KeyEvent.KEYCODE_DPAD_DOWN),
    DpadLeft(0x0004, "D-pad Left", KeyEvent.KEYCODE_DPAD_LEFT),
    DpadRight(0x0008, "D-pad Right", KeyEvent.KEYCODE_DPAD_RIGHT),
    Start(0x0010, "Start", KeyEvent.KEYCODE_BUTTON_START),
    Back(0x0020, "Back", KeyEvent.KEYCODE_BUTTON_SELECT),
    LeftThumb(0x0040, "Left stick click", KeyEvent.KEYCODE_BUTTON_THUMBL),
    RightThumb(0x0080, "Right stick click", KeyEvent.KEYCODE_BUTTON_THUMBR),
    LeftShoulder(0x0100, "Left bumper", KeyEvent.KEYCODE_BUTTON_L1),
    RightShoulder(0x0200, "Right bumper", KeyEvent.KEYCODE_BUTTON_R1),
    Guide(0x0400, "Guide", KeyEvent.KEYCODE_BUTTON_MODE),
    A(0x1000, "A", KeyEvent.KEYCODE_BUTTON_A),
    B(0x2000, "B", KeyEvent.KEYCODE_BUTTON_B),
    X(0x4000, "X", KeyEvent.KEYCODE_BUTTON_X),
    Y(0x8000, "Y", KeyEvent.KEYCODE_BUTTON_Y),
}
