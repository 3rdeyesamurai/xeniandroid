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

    // ---- Sustained 30 (ADR-0013 decision 5) ----

    @Test
    fun sustained30IsOffByDefault() {
        val s = vm().state.value
        assertFalse(s.sustained30Enabled)
        assertFalse(s.sustained30ConfirmPending)
        assertTrue(runtime.fpsFloorCalls.isEmpty())
    }

    @Test
    fun turningSustained30OnOnlyOpensTheWarningUntilConfirmed() {
        val v = vm()
        v.requestSustained30(true)
        assertTrue(v.state.value.sustained30ConfirmPending)
        assertFalse(v.state.value.sustained30Enabled)
        assertTrue("nothing reaches native before the user confirms", runtime.fpsFloorCalls.isEmpty())
        assertFalse(store.getBoolean(ThermalViewModel.KEY_SUSTAINED_30, false))
    }

    @Test
    fun confirmingPersistsAndSetsTheFloorTo30() {
        runtime.fpsFloorStatus = XeStatus.OK
        val v = vm()
        v.requestSustained30(true)
        v.confirmSustained30()
        assertTrue(v.state.value.sustained30Enabled)
        assertFalse(v.state.value.sustained30ConfirmPending)
        assertEquals(listOf(30), runtime.fpsFloorCalls)
        assertTrue(store.getBoolean(ThermalViewModel.KEY_SUSTAINED_30, false))
        assertTrue("survives a new view model", vm().state.value.sustained30Enabled)
    }

    @Test
    fun cancellingTheWarningChangesNothing() {
        val v = vm()
        v.requestSustained30(true)
        v.cancelSustained30()
        assertFalse(v.state.value.sustained30ConfirmPending)
        assertFalse(v.state.value.sustained30Enabled)
        assertTrue(runtime.fpsFloorCalls.isEmpty())
        v.confirmSustained30() // nothing pending: no-op
        assertTrue(runtime.fpsFloorCalls.isEmpty())
        assertFalse(store.getBoolean(ThermalViewModel.KEY_SUSTAINED_30, false))
    }

    @Test
    fun turningItOffNeedsNoConfirmationAndClearsTheFloor() {
        store.putBoolean(ThermalViewModel.KEY_SUSTAINED_30, true)
        val v = vm()
        v.requestSustained30(false)
        assertFalse(v.state.value.sustained30ConfirmPending)
        assertFalse(v.state.value.sustained30Enabled)
        assertEquals(listOf(0), runtime.fpsFloorCalls)
        assertFalse(store.getBoolean(ThermalViewModel.KEY_SUSTAINED_30, true))
    }

    @Test
    fun sustained30AndThermalModeAreIndependent() {
        val v = vm()
        v.setThermalMode(true)
        v.requestSustained30(true)
        v.confirmSustained30()
        assertTrue(v.state.value.thermalModeEnabled && v.state.value.sustained30Enabled)
        assertEquals(listOf(true), runtime.thermalModeCalls)
        assertEquals(listOf(30), runtime.fpsFloorCalls)
    }

    @Test
    fun beforeTheRuntimeIsUpTheFloorIsSavedAndMarkedPending() {
        runtime.fpsFloorStatus = XeStatus.NOT_INITIALIZED
        val v = vm()
        v.requestSustained30(true)
        v.confirmSustained30()
        assertTrue(v.state.value.floorPendingUntilRuntime)
        assertFalse(v.state.value.floorRejected)
        runtime.fpsFloorStatus = XeStatus.OK
        v.applyStoredModeToRuntime()
        assertEquals(listOf(30, 30), runtime.fpsFloorCalls)
        assertFalse(v.state.value.floorPendingUntilRuntime)
    }

    @Test
    fun aRejectedFloorIsReportedAndAMissingSymbolNeverCrashes() {
        runtime.fpsFloorStatus = XeStatus.INVALID_ARG
        val v = vm()
        v.requestSustained30(true)
        v.confirmSustained30()
        assertTrue(v.state.value.floorRejected)
        val unlinked = object : com.xenia.fold7.nativebridge.RuntimeBridge by FakeRuntimeBridge() {
            override fun setFpsFloor(fps: Int): XeStatus = throw UnsatisfiedLinkError("nativeRtSetFpsFloor")
        }
        val u = ThermalViewModel(unlinked, InMemoryKeyValueStore(), power, "samsung")
        u.requestSustained30(true)
        u.confirmSustained30()
        assertTrue("still stored for the next start", u.state.value.sustained30Enabled)
        assertEquals(XeStatus.UNSUPPORTED_PLATFORM_API, u.state.value.lastFloorStatus)
    }

    @Test
    fun theWarningIsTheAdrTextVerbatim() {
        assertEquals(
            "Keeps the app from lowering its frame cap below 30 FPS when the phone gets warm. The phone will run hotter. " +
                "Android still slows the processor when it gets hot, and this app cannot change that, so some games will " +
                "still drop below 30 FPS.",
            SUSTAINED_30_WARNING,
        )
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
