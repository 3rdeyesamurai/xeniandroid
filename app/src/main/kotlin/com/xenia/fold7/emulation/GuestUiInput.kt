package com.xenia.fold7.emulation

import android.view.KeyEvent
import android.view.MotionEvent
import com.xenia.fold7.nativebridge.NativeRuntimeApi

/**
 * Forwards game-surface touch and keyboard input to the Xenia ImGui dialogs (profile creation, sign-in).
 * Gamepad routing stays in [com.xenia.fold7.input.GamepadEventRouter]; this path is only for the guest UI.
 */
class GuestUiInput(private val api: NativeRuntimeApi?) {
    fun onTouch(event: MotionEvent): Boolean {
        val native = api ?: return false
        val action = event.actionMasked
        when (action) {
            MotionEvent.ACTION_POINTER_DOWN, MotionEvent.ACTION_POINTER_UP -> {
                val index = event.actionIndex
                val mapped = if (action == MotionEvent.ACTION_POINTER_DOWN) ACTION_DOWN else ACTION_UP
                native.uiTouch(event.getPointerId(index), mapped, event.getX(index), event.getY(index))
            }
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP, MotionEvent.ACTION_MOVE, MotionEvent.ACTION_CANCEL -> {
                val mapped = when (action) {
                    MotionEvent.ACTION_DOWN -> ACTION_DOWN
                    MotionEvent.ACTION_UP -> ACTION_UP
                    MotionEvent.ACTION_CANCEL -> ACTION_CANCEL
                    else -> ACTION_MOVE
                }
                for (i in 0 until event.pointerCount) {
                    native.uiTouch(event.getPointerId(i), mapped, event.getX(i), event.getY(i))
                }
            }
            else -> return false
        }
        return true
    }

    fun onKey(event: KeyEvent): Boolean {
        val native = api ?: return false
        if (event.action != KeyEvent.ACTION_DOWN && event.action != KeyEvent.ACTION_UP) return false
        val down = event.action == KeyEvent.ACTION_DOWN
        val virtualKey = virtualKeyFor(event.keyCode)
        if (virtualKey != 0) {
            native.uiKey(virtualKey, down)
        }
        if (down) {
            val unicode = event.unicodeChar
            if (unicode > 0) {
                native.uiChar(unicode)
            }
        }
        return virtualKey != 0 || event.unicodeChar > 0
    }

    fun commitText(text: CharSequence) {
        val native = api ?: return
        for (ch in text) {
            native.uiChar(ch.code)
        }
    }

    fun deleteBackward(count: Int = 1) {
        val native = api ?: return
        repeat(count.coerceAtLeast(1)) {
            native.uiKey(VK_BACK, true)
            native.uiKey(VK_BACK, false)
        }
    }

    fun pressEnter() {
        val native = api ?: return
        native.uiKey(VK_RETURN, true)
        native.uiKey(VK_RETURN, false)
        native.uiChar('\n'.code)
    }

    fun wantsText(): Boolean = api?.uiWantsText() == true

    companion object {
        const val ACTION_DOWN = 0
        const val ACTION_UP = 1
        const val ACTION_CANCEL = 2
        const val ACTION_MOVE = 3

        const val VK_BACK = 0x08
        const val VK_TAB = 0x09
        const val VK_RETURN = 0x0D
        const val VK_SHIFT = 0x10
        const val VK_ESCAPE = 0x1B
        const val VK_SPACE = 0x20
        const val VK_LEFT = 0x25
        const val VK_UP = 0x26
        const val VK_RIGHT = 0x27
        const val VK_DOWN = 0x28
        const val VK_DELETE = 0x2E

        fun virtualKeyFor(keyCode: Int): Int = when (keyCode) {
            KeyEvent.KEYCODE_DEL -> VK_BACK
            KeyEvent.KEYCODE_FORWARD_DEL -> VK_DELETE
            KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> VK_RETURN
            KeyEvent.KEYCODE_TAB -> VK_TAB
            KeyEvent.KEYCODE_ESCAPE -> VK_ESCAPE
            KeyEvent.KEYCODE_SPACE -> VK_SPACE
            KeyEvent.KEYCODE_SHIFT_LEFT, KeyEvent.KEYCODE_SHIFT_RIGHT -> VK_SHIFT
            KeyEvent.KEYCODE_DPAD_LEFT -> VK_LEFT
            KeyEvent.KEYCODE_DPAD_UP -> VK_UP
            KeyEvent.KEYCODE_DPAD_RIGHT -> VK_RIGHT
            KeyEvent.KEYCODE_DPAD_DOWN -> VK_DOWN
            in KeyEvent.KEYCODE_0..KeyEvent.KEYCODE_9 -> 0x30 + (keyCode - KeyEvent.KEYCODE_0)
            in KeyEvent.KEYCODE_A..KeyEvent.KEYCODE_Z -> 0x41 + (keyCode - KeyEvent.KEYCODE_A)
            else -> 0
        }
    }
}
