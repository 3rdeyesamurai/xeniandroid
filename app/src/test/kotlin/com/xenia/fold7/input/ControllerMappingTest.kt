package com.xenia.fold7.input

import android.view.KeyEvent
import com.xenia.fold7.core.InMemoryKeyValueStore
import com.xenia.fold7.nativebridge.fake.FakeInputConfigBridge
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class ControllerMappingTest {
    private fun ControllerMapping.applied(r: RebindResult) = (r as RebindResult.Applied).mapping

    @Test
    fun defaultsAreUniqueAndCoverEveryXInputButton() {
        val d = ControllerMapping.DEFAULT
        assertEquals(XInputButton.entries.size, d.bindings.size)
        assertEquals(d.bindings.size, d.bindings.values.toSet().size)
        assertEquals(KeyEvent.KEYCODE_BUTTON_A, d.keyCodeFor(XInputButton.A))
        assertTrue(d.isDefault)
    }

    @Test
    fun xinputMasksMatchTheContractBitmask() {
        assertEquals(0x1000, XInputButton.A.mask)
        assertEquals(0x8000, XInputButton.Y.mask)
        assertEquals(0x0001, XInputButton.DpadUp.mask)
        assertEquals("masks are single bits and unique", XInputButton.entries.size, XInputButton.entries.map { it.mask }.toSet().size)
        assertTrue(XInputButton.entries.all { Integer.bitCount(it.mask) == 1 })
    }

    @Test
    fun rebindToFreeKeyApplies() {
        val m = ControllerMapping.DEFAULT
        val r = m.applied(m.rebind(XInputButton.A, KeyEvent.KEYCODE_BUTTON_C))
        assertEquals(KeyEvent.KEYCODE_BUTTON_C, r.keyCodeFor(XInputButton.A))
        assertNull(r.buttonFor(KeyEvent.KEYCODE_BUTTON_A))
        assertFalse(r.isDefault)
    }

    @Test
    fun rebindToUsedKeyIsAConflictUnlessSwapping() {
        val m = ControllerMapping.DEFAULT
        val conflict = m.rebind(XInputButton.A, KeyEvent.KEYCODE_BUTTON_B) as RebindResult.Conflict
        assertEquals(XInputButton.B, conflict.existing)
        val swapped = m.applied(m.rebind(XInputButton.A, KeyEvent.KEYCODE_BUTTON_B, ConflictPolicy.Swap))
        assertEquals(KeyEvent.KEYCODE_BUTTON_B, swapped.keyCodeFor(XInputButton.A))
        assertEquals(KeyEvent.KEYCODE_BUTTON_A, swapped.keyCodeFor(XInputButton.B))
        assertEquals("keys stay unique after a swap", swapped.bindings.size, swapped.bindings.values.toSet().size)
    }

    @Test
    fun rebindingToTheSameKeyIsANoOp() {
        val m = ControllerMapping.DEFAULT
        assertEquals(m, m.applied(m.rebind(XInputButton.A, KeyEvent.KEYCODE_BUTTON_A)))
    }

    @Test
    fun resetButtonRestoresDefaultEvenWhenAnotherButtonTookItsKey() {
        val m = ControllerMapping.DEFAULT
        val moved = m.applied(m.rebind(XInputButton.B, KeyEvent.KEYCODE_BUTTON_A, ConflictPolicy.Swap))
        val reset = moved.resetButton(XInputButton.A)
        assertEquals(KeyEvent.KEYCODE_BUTTON_A, reset.keyCodeFor(XInputButton.A))
        assertEquals(reset.bindings.size, reset.bindings.values.toSet().size)
    }

    @Test
    fun serializationRoundTripsAndRecoversFromGarbage() {
        val m = ControllerMapping.DEFAULT.let { it.applied(it.rebind(XInputButton.X, KeyEvent.KEYCODE_BUTTON_C)) }
        assertEquals(m, ControllerMapping.deserialize(m.serialize()))
        assertEquals(ControllerMapping.DEFAULT, ControllerMapping.deserialize(null))
        assertEquals(ControllerMapping.DEFAULT, ControllerMapping.deserialize("garbage;;=;A=zz"))
        // Duplicate key codes in storage are invalid: fall back to defaults instead of binding two buttons to one key.
        assertEquals(ControllerMapping.DEFAULT, ControllerMapping.deserialize("A=96;B=96"))
    }

    @Test
    fun deadzoneDefaultsAndValidation() {
        val d = DeadzoneConfig()
        assertEquals(0.06f, d.leftStick, 0.001f)
        assertEquals(0.06f, d.rightStick, 0.001f)
        // A title's own XInput deadzone stacks on the native one: native + game * (1 - native).
        assertEquals(0.285f, d.leftStick + 7849f / 32767f * (1f - d.leftStick), 0.001f)
        assertEquals(0.1176f, d.trigger, 0.001f)
        assertThrows(IllegalArgumentException::class.java) { DeadzoneConfig(leftStick = 0.9f) }
        assertEquals(0.5f, DeadzoneConfig.coerced(2f, -1f, 0.1f).leftStick, 0f)
        assertEquals(0f, DeadzoneConfig.coerced(2f, -1f, 0.1f).rightStick, 0f)
    }

    // ---- view model ----

    private val store = InMemoryKeyValueStore()
    private val bridge = FakeInputConfigBridge()
    private fun vm() = ControllerMapperViewModel(store, bridge)

    @Test
    fun viewModelPushesInitialConfigToNative() {
        vm()
        assertEquals(ControllerMapping.DEFAULT, bridge.applied.single().mapping)
    }

    @Test
    fun captureFlowRebindsPersistsAndPushes() {
        val v = vm()
        v.startListening(XInputButton.A)
        assertTrue(v.onKeyCaptured(KeyEvent.KEYCODE_BUTTON_C))
        assertEquals(KeyEvent.KEYCODE_BUTTON_C, v.state.value.mapping.keyCodeFor(XInputButton.A))
        assertNull(v.state.value.listeningFor)
        assertEquals(v.state.value.mapping, bridge.applied.last().mapping)
        assertEquals(v.state.value.mapping, vm().state.value.mapping)
    }

    @Test
    fun conflictIsSurfacedThenSwapResolvesIt() {
        val v = vm()
        v.startListening(XInputButton.A)
        v.onKeyCaptured(KeyEvent.KEYCODE_BUTTON_B)
        assertEquals(PendingConflict(XInputButton.A, KeyEvent.KEYCODE_BUTTON_B, XInputButton.B), v.state.value.pendingConflict)
        assertTrue("still listening while a conflict is pending", v.state.value.listeningFor != null)
        v.resolveConflictBySwapping()
        assertEquals(KeyEvent.KEYCODE_BUTTON_B, v.state.value.mapping.keyCodeFor(XInputButton.A))
        assertEquals(KeyEvent.KEYCODE_BUTTON_A, v.state.value.mapping.keyCodeFor(XInputButton.B))
        assertNull(v.state.value.pendingConflict)
    }

    @Test
    fun keysAreIgnoredWhenNotListeningAndSystemKeysAreNeverBound() {
        val v = vm()
        assertFalse(v.onKeyCaptured(KeyEvent.KEYCODE_BUTTON_C))
        v.startListening(XInputButton.A)
        assertTrue(v.onKeyCaptured(KeyEvent.KEYCODE_BACK))
        assertEquals(XInputButton.A, v.state.value.listeningFor)
        assertEquals(KeyEvent.KEYCODE_BUTTON_A, v.state.value.mapping.keyCodeFor(XInputButton.A))
    }

    @Test
    fun deadzonesPauseFlagAndResetAllPersistAndPush() {
        val v = vm()
        v.setDeadzones(0.3f, 0.1f, 0.05f)
        v.setPauseOnDisconnect(false)
        val reloaded = vm().state.value
        assertEquals(DeadzoneConfig(0.3f, 0.1f, 0.05f), reloaded.deadzones)
        assertFalse(reloaded.pauseOnDisconnect)
        v.resetAll()
        assertEquals(DeadzoneConfig(), v.state.value.deadzones)
        assertEquals(DeadzoneConfig(), bridge.applied.last().deadzones)
        assertEquals(ControllerMapping.DEFAULT, vm().state.value.mapping)
    }
}
