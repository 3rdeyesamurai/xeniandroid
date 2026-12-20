package com.xenia.fold7.input

import android.content.Context
import android.hardware.input.InputManager
import android.view.InputDevice
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow

interface GamepadSource {
    fun gamepads(): Flow<List<GamepadInfo>>
}

/** Lists attached gamepads for display only; the actual input path is native (FR-INP-1). */
class InputManagerGamepadSource(private val context: Context) : GamepadSource {
    override fun gamepads(): Flow<List<GamepadInfo>> = callbackFlow {
        val im = context.getSystemService(Context.INPUT_SERVICE) as InputManager
        fun isGamepad(d: InputDevice): Boolean =
            (d.sources and InputDevice.SOURCE_GAMEPAD) == InputDevice.SOURCE_GAMEPAD ||
                (d.sources and InputDevice.SOURCE_JOYSTICK) == InputDevice.SOURCE_JOYSTICK
        fun snapshot(): List<GamepadInfo> = InputDevice.getDeviceIds().toList().mapNotNull { InputDevice.getDevice(it) }
            .filter(::isGamepad)
            .map { GamepadInfo(it.id, it.name) }
        val listener = object : InputManager.InputDeviceListener {
            override fun onInputDeviceAdded(deviceId: Int) { trySend(snapshot()) }
            override fun onInputDeviceRemoved(deviceId: Int) { trySend(snapshot()) }
            override fun onInputDeviceChanged(deviceId: Int) { trySend(snapshot()) }
        }
        im.registerInputDeviceListener(listener, null)
        trySend(snapshot())
        awaitClose { im.unregisterInputDeviceListener(listener) }
    }
}
