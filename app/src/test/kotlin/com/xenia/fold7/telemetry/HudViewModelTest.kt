package com.xenia.fold7.telemetry

import com.xenia.fold7.core.InMemoryKeyValueStore
import com.xenia.fold7.testutil.MainDispatcherRule
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.emitAll
import kotlinx.coroutines.flow.flow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

class HudViewModelTest {
    @get:Rule val main = MainDispatcherRule()


    private class FakeSource(val flow: Flow<TelemetryParseResult>) : TelemetrySource {
        var subscriptions = 0
        override fun snapshots(): Flow<TelemetryParseResult> = flow {
            subscriptions++
            emitAll(flow)
        }
    }

    @Test
    fun hudIsOffByDefaultAndDoesNotSubscribeToTelemetry() {
        val shared = MutableSharedFlow<TelemetryParseResult>(extraBufferCapacity = 8)
        val src = FakeSource(shared)
        val vm = HudViewModel(src, InMemoryKeyValueStore())
        assertFalse(vm.state.value.enabled)
        assertEquals(0, src.subscriptions)
    }

    @Test
    fun enablingStartsCollectingAndDisablingStopsAndClears() {
        val shared = MutableSharedFlow<TelemetryParseResult>(extraBufferCapacity = 8)
        val src = FakeSource(shared)
        val store = InMemoryKeyValueStore()
        val vm = HudViewModel(src, store)
        vm.setEnabled(true)
        assertEquals(1, src.subscriptions)
        assertTrue(shared.tryEmit(TelemetrySnapshotParser.parse(MockTelemetryJson.at(3))))
        assertEquals(3L, vm.state.value.snapshot?.frameIndex)
        assertTrue(shared.tryEmit(TelemetryParseResult.Failure("bad")))
        assertEquals(1, vm.state.value.parseFailures)
        assertEquals("bad", vm.state.value.lastError)
        vm.setEnabled(false)
        assertEquals(null, vm.state.value.snapshot)
        assertEquals(0, shared.subscriptionCount.value)
        assertTrue(store.getBoolean(HudViewModel.KEY_HUD_ENABLED, false) == false)
    }

    @Test
    fun togglingFiftyTimesNeverLeaksCollectors() {
        val shared = MutableSharedFlow<TelemetryParseResult>(extraBufferCapacity = 8)
        val vm = HudViewModel(FakeSource(shared), InMemoryKeyValueStore())
        repeat(50) { vm.setEnabled(true); vm.setEnabled(false) }
        assertEquals(0, shared.subscriptionCount.value)
        vm.setEnabled(true)
        assertEquals(1, shared.subscriptionCount.value)
    }

    @Test
    fun persistedEnabledHudResumesCollecting() {
        val store = InMemoryKeyValueStore().apply { putBoolean(HudViewModel.KEY_HUD_ENABLED, true) }
        val shared = MutableSharedFlow<TelemetryParseResult>(extraBufferCapacity = 8)
        val vm = HudViewModel(FakeSource(shared), store)
        assertTrue(vm.state.value.enabled)
        assertEquals(1, shared.subscriptionCount.value)
    }
}
