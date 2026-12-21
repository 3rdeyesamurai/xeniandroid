package com.xenia.fold7.input

import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import com.xenia.fold7.nativebridge.fake.FakeInputEventBridge
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class GamepadEventRouterTest {
    private val bridge = FakeInputEventBridge()
    private val router = GamepadEventRouter(bridge).apply { enabled = true }
    private val pad = InputDevice.SOURCE_GAMEPAD or InputDevice.SOURCE_JOYSTICK

    @Test
    fun disablingTheRouterMarksThePlayerDisconnected() {
        router.onGamepadsChanged(1)
        router.enabled = false
        router.enabled = false // no change, no second call
        assertEquals(listOf(0 to true, 0 to false), bridge.connected.drop(1))
    }

    @Test
    fun theLastPadLeavingDisconnectsWhileEnabled() {
        router.onGamepadsChanged(1)
        router.onGamepadsChanged(0)
        assertEquals(0 to false, bridge.connected.last())
    }

    @Test
    fun padChangesWhileDisabledDoNotTouchNative() {
        router.enabled = false
        val before = bridge.connected.size
        router.onGamepadsChanged(0)
        assertEquals(before, bridge.connected.size)
    }

    @Test
    fun gamepadKeysAreForwardedAndConsumed() {
        assertTrue(router.onKey(KeyEvent.KEYCODE_BUTTON_A, KeyEvent.ACTION_DOWN, pad, 0))
        assertTrue(router.onKey(KeyEvent.KEYCODE_BUTTON_A, KeyEvent.ACTION_UP, pad, 0))
        assertEquals(listOf(Triple(0, KeyEvent.KEYCODE_BUTTON_A, true), Triple(0, KeyEvent.KEYCODE_BUTTON_A, false)), bridge.keys)
    }

    @Test
    fun keyRepeatsAreConsumedButNotRepushed() {
        assertTrue(router.onKey(KeyEvent.KEYCODE_BUTTON_B, KeyEvent.ACTION_DOWN, pad, 3))
        assertTrue(bridge.keys.isEmpty())
    }

    @Test
    fun nothingIsCapturedWhileNoGameSurfaceIsAttached() {
        router.enabled = false
        assertFalse(router.onKey(KeyEvent.KEYCODE_BUTTON_A, KeyEvent.ACTION_DOWN, pad, 0))
        assertFalse(router.onMotion(1, pad, true, { 0.5f }))
        assertTrue(bridge.keys.isEmpty() && bridge.motions.isEmpty())
    }

    @Test
    fun systemNavigationKeysAndTouchKeyboardAreNeverCaptured() {
        for (k in listOf(KeyEvent.KEYCODE_BACK, KeyEvent.KEYCODE_HOME, KeyEvent.KEYCODE_APP_SWITCH, KeyEvent.KEYCODE_POWER)) {
            assertFalse(router.onKey(k, KeyEvent.ACTION_DOWN, pad, 0))
        }
        assertFalse(router.onKey(KeyEvent.KEYCODE_A, KeyEvent.ACTION_DOWN, InputDevice.SOURCE_KEYBOARD, 0))
        assertTrue(bridge.keys.isEmpty())
    }

    @Test
    @Suppress("DEPRECATION") // ACTION_MULTIPLE is deprecated, but a device can still deliver it: it must be ignored.
    fun otherKeyActionsAreIgnored() {
        assertFalse(router.onKey(KeyEvent.KEYCODE_BUTTON_A, KeyEvent.ACTION_MULTIPLE, pad, 0))
    }

    @Test
    fun joystickMotionReadsAllTenAxesInContractOrder() {
        val values = mapOf(
            MotionEvent.AXIS_X to 0.1f, MotionEvent.AXIS_Y to 0.2f, MotionEvent.AXIS_Z to 0.3f, MotionEvent.AXIS_RZ to 0.4f,
            MotionEvent.AXIS_LTRIGGER to 0.5f, MotionEvent.AXIS_RTRIGGER to 0.6f, MotionEvent.AXIS_BRAKE to 0.7f,
            MotionEvent.AXIS_GAS to 0.8f, MotionEvent.AXIS_HAT_X to 1f, MotionEvent.AXIS_HAT_Y to -1f,
        )
        assertTrue(router.onMotion(7, pad, true) { values.getValue(it) })
        assertEquals(listOf(com.xenia.fold7.nativebridge.MotionAxes(0.1f, 0.2f, 0.3f, 0.4f, 0.5f, 0.6f, 0.7f, 0.8f, 1f, -1f)), bridge.motions)
    }

    @Test
    fun nonMoveOrNonJoystickMotionIsNotTaken() {
        assertFalse(router.onMotion(7, pad, false) { 0f })
        assertFalse(router.onMotion(7, InputDevice.SOURCE_TOUCHSCREEN, true) { 0f })
    }
}
