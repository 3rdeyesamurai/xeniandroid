package com.xenia.fold7.emulation

import android.view.KeyEvent
import com.xenia.fold7.nativebridge.fake.RecordingNativeRuntimeApi
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class GuestUiInputTest {
    @Test
    fun mapsTypingKeysToXeniaVirtualKeys() {
        assertEquals(GuestUiInput.VK_BACK, GuestUiInput.virtualKeyFor(KeyEvent.KEYCODE_DEL))
        assertEquals(GuestUiInput.VK_RETURN, GuestUiInput.virtualKeyFor(KeyEvent.KEYCODE_ENTER))
        assertEquals(GuestUiInput.VK_SPACE, GuestUiInput.virtualKeyFor(KeyEvent.KEYCODE_SPACE))
        assertEquals(0x41, GuestUiInput.virtualKeyFor(KeyEvent.KEYCODE_A))
        assertEquals(0x5A, GuestUiInput.virtualKeyFor(KeyEvent.KEYCODE_Z))
        assertEquals(0x30, GuestUiInput.virtualKeyFor(KeyEvent.KEYCODE_0))
        assertEquals(0, GuestUiInput.virtualKeyFor(KeyEvent.KEYCODE_BUTTON_A))
    }

    @Test
    fun commitTextAndBackspaceReachNative() {
        val api = RecordingNativeRuntimeApi()
        val ui = GuestUiInput(api)
        ui.commitText("Ab")
        ui.deleteBackward()
        ui.pressEnter()
        assertEquals(
            listOf("uiChar(65)", "uiChar(98)", "uiKey(8,true)", "uiKey(8,false)", "uiKey(13,true)", "uiKey(13,false)", "uiChar(10)"),
            api.calls,
        )
    }

    @Test
    fun wantsTextReadsTheNativeFlag() {
        val api = RecordingNativeRuntimeApi()
        val ui = GuestUiInput(api)
        assertFalse(ui.wantsText())
        api.wantsText = true
        assertTrue(ui.wantsText())
    }

    @Test
    fun missingNativeApiIsANoOp() {
        val ui = GuestUiInput(null)
        ui.commitText("x")
        ui.deleteBackward()
        assertFalse(ui.wantsText())
    }
}
