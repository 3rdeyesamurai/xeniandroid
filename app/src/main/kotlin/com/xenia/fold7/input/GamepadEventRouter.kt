package com.xenia.fold7.input

import android.view.InputDevice
import android.view.KeyEvent
import com.xenia.fold7.nativebridge.InputEventBridge
import com.xenia.fold7.nativebridge.MotionAxes

/** Raw Android axis values for one motion event, already read from the `MotionEvent` by the Activity. */
fun interface AxisReader {
    fun axis(axis: Int): Float
}

/**
 * Routes gamepad key and joystick events to `input_mapper` (`xe_input_push_key` / `xe_input_push_motion`) while a game surface
 * is attached ([enabled]). Pure Kotlin over [InputEventBridge] so it is unit-testable; the Activity only feeds it event fields.
 * Single player in v1: everything goes to player 0. Back/Home/App-switch/Power are never captured (system navigation).
 * Returns true when the event was taken (the Activity then must not dispatch it further).
 */
class GamepadEventRouter(private val bridge: InputEventBridge, private val playerIdx: Int = 0) {
    @Volatile
    private var enabledFlag = false

    @Volatile
    private var padCount = 0

    /** Turning this off marks the player disconnected natively so no button or stick stays held. */
    var enabled: Boolean
        get() = enabledFlag
        set(value) {
            if (enabledFlag == value) return
            enabledFlag = value
            bridge.setConnected(playerIdx, value && padCount > 0)
        }

    /** Called with the number of attached gamepads; the last one leaving clears the native slot. */
    fun onGamepadsChanged(count: Int) {
        padCount = count
        if (enabledFlag) bridge.setConnected(playerIdx, count > 0)
    }

    fun onKey(keyCode: Int, action: Int, source: Int, repeatCount: Int): Boolean {
        if (!enabled || !isGamepad(source) || keyCode in ControllerMapperViewModel.RESERVED_KEYS) return false
        when (action) {
            KeyEvent.ACTION_DOWN -> if (repeatCount == 0) bridge.pushKey(playerIdx, keyCode, true)
            KeyEvent.ACTION_UP -> bridge.pushKey(playerIdx, keyCode, false)
            else -> return false
        }
        return true
    }

    fun onMotion(deviceId: Int, source: Int, isMove: Boolean, axes: AxisReader): Boolean {
        if (!enabled || !isMove || (source and InputDevice.SOURCE_JOYSTICK) != InputDevice.SOURCE_JOYSTICK) return false
        bridge.pushMotion(playerIdx, deviceId, readAxes(axes))
        return true
    }

    companion object {
        fun isGamepad(source: Int): Boolean =
            (source and InputDevice.SOURCE_GAMEPAD) == InputDevice.SOURCE_GAMEPAD ||
                (source and InputDevice.SOURCE_JOYSTICK) == InputDevice.SOURCE_JOYSTICK

        /** X/Y left stick, Z/RZ right stick, LTRIGGER/RTRIGGER, BRAKE/GAS and the hat, as `XeRawMotionAxes` expects. */
        fun readAxes(r: AxisReader) = MotionAxes(
            lx = r.axis(android.view.MotionEvent.AXIS_X),
            ly = r.axis(android.view.MotionEvent.AXIS_Y),
            rx = r.axis(android.view.MotionEvent.AXIS_Z),
            ry = r.axis(android.view.MotionEvent.AXIS_RZ),
            ltrigger = r.axis(android.view.MotionEvent.AXIS_LTRIGGER),
            rtrigger = r.axis(android.view.MotionEvent.AXIS_RTRIGGER),
            brake = r.axis(android.view.MotionEvent.AXIS_BRAKE),
            gas = r.axis(android.view.MotionEvent.AXIS_GAS),
            hatX = r.axis(android.view.MotionEvent.AXIS_HAT_X),
            hatY = r.axis(android.view.MotionEvent.AXIS_HAT_Y),
        )
    }
}
