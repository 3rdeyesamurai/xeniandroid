package com.xenia.fold7.thermal

import com.xenia.fold7.core.InMemoryKeyValueStore
import com.xenia.fold7.nativebridge.XeStatus
import com.xenia.fold7.nativebridge.fake.FakeRuntimeBridge
import com.xenia.fold7.testutil.MainDispatcherRule
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

class ThermalViewModelTest {
    @get:Rule val main = MainDispatcherRule()

    private val runtime = FakeRuntimeBridge()
    private val store = InMemoryKeyValueStore()
    private val charging = MutableStateFlow(false)
    private val power = object : PowerStateSource {
        override fun isCharging(): Flow<Boolean> = charging
    }

    private fun vm(manufacturer: String? = "samsung") = ThermalViewModel(runtime, store, power, manufacturer)

    @Test
    fun thermalModeIsOffByDefaultAndBinary() {
        assertFalse(vm().state.value.thermalModeEnabled)
    }

    @Test
    fun togglePersistsAndForwardsToRuntime() {
        val v = vm()
        v.setThermalMode(true)
        assertEquals(listOf(true), runtime.thermalModeCalls)
        assertTrue(store.getBoolean(ThermalViewModel.KEY_THERMAL_MODE, false))
        assertTrue(vm().state.value.thermalModeEnabled)
    }

    @Test
    fun toggleBeforeASessionIsSavedAndReappliedAtSessionStart() {
        runtime.thermalModeStatus = XeStatus.NOT_INITIALIZED
        val v = vm()
        v.setThermalMode(true)
        assertTrue(v.state.value.pendingUntilSession)
        runtime.thermalModeStatus = XeStatus.OK
        v.applyStoredModeToRuntime()
        assertFalse(v.state.value.pendingUntilSession)
        assertEquals(listOf(true, true), runtime.thermalModeCalls)
    }

    @Test
    fun guidanceAppearsOnlyWhileCharging() {
        val v = vm()
        assertFalse(v.state.value.showGuidance)
        charging.value = true
        assertTrue(v.state.value.showGuidance)
        charging.value = false
        assertFalse(v.state.value.showGuidance)
    }

    @Test
    fun dismissHidesForTheSessionOnly() {
        val v = vm()
        charging.value = true
        v.dismissGuidance(dontShowAgain = false)
        assertFalse(v.state.value.showGuidance)
        assertFalse(store.getBoolean(ThermalViewModel.KEY_GUIDANCE_OFF, false))
        assertTrue("a new session (new view model) shows it again", run { vm().state.value.showGuidance })
    }

    @Test
    fun dontShowAgainPersistsUntilReenabled() {
        val v = vm()
        charging.value = true
        v.dismissGuidance(dontShowAgain = true)
        assertTrue(store.getBoolean(ThermalViewModel.KEY_GUIDANCE_OFF, false))
        assertFalse(vm().state.value.showGuidance)
        v.reenableGuidance()
        assertTrue(v.state.value.showGuidance)
        assertFalse(store.getBoolean(ThermalViewModel.KEY_GUIDANCE_OFF, true))
    }

    @Test
    fun samsungGetsSpecificCopyOthersGetGenericAndNeitherClaimsToToggle() {
        val sam = BypassGuidance.textFor("SAMSUNG")
        val other = BypassGuidance.textFor("Google")
        assertTrue(sam.isSamsung && sam.body.contains("Pause USB Power Delivery"))
        assertFalse(other.isSamsung)
        assertFalse(other.body.contains("Samsung"))
        for (t in listOf(sam, other, BypassGuidance.textFor(null))) assertTrue(t.body.contains("cannot change"))
    }

    @Test
    fun policyTruthTable() {
        for (charging in listOf(true, false)) for (off in listOf(true, false)) for (dismissed in listOf(true, false)) {
            assertEquals(charging && !off && !dismissed, BypassGuidance.shouldShow(charging, off, dismissed))
        }
    }
}
