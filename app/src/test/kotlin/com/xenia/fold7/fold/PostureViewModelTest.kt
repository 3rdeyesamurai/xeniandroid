package com.xenia.fold7.fold

import com.xenia.fold7.core.InMemoryKeyValueStore
import com.xenia.fold7.nativebridge.FoldPosture
import com.xenia.fold7.nativebridge.SurfaceUpdate
import com.xenia.fold7.nativebridge.fake.FakeRuntimeBridge
import com.xenia.fold7.testutil.MainDispatcherRule
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

class PostureViewModelTest {
    @get:Rule val main = MainDispatcherRule()

    private val runtime = FakeRuntimeBridge()
    private val store = InMemoryKeyValueStore()
    private fun vm() = PostureViewModel(runtime, store)
    private val flexHinge = HingeSnapshot(HingeState.HalfOpened, HingeOrientation.Horizontal, HingeBounds(0, 1000, 2184, 1040))
    private val flexWindow = WindowSnapshot(840f, 750f, flexHinge)
    private val flatWindow = WindowSnapshot(840f, 750f, null)
    private val coverWindow = WindowSnapshot(360f, 800f, null)

    @Test
    fun noRuntimeCallsWhileNoSurfaceIsAttached() {
        val v = vm()
        v.onWindowChanged(flexWindow, 2184, 2000)
        assertTrue(runtime.surfaceUpdates.isEmpty())
        assertEquals(FoldPosture.HalfOpenedFlex, v.state.value.posture)
    }

    @Test
    fun attachingASurfacePushesCurrentGeometry() {
        val v = vm()
        v.onWindowChanged(flatWindow, 2184, 1968)
        v.setSurfaceAttached(true)
        assertEquals(listOf(SurfaceUpdate(2184, 1968, FoldPosture.UnfoldedFlat, true)), runtime.surfaceUpdates)
    }

    @Test
    fun postureChangesWhileAttachedPushOneUpdateEach_withoutDuplicates() {
        val v = vm()
        v.setSurfaceAttached(true)
        v.onWindowChanged(flatWindow, 2184, 1968)
        v.onWindowChanged(flatWindow, 2184, 1968) // identical: deduplicated
        v.onWindowChanged(flexWindow, 2184, 1968)
        v.onWindowChanged(coverWindow, 1080, 2520)
        assertEquals(
            listOf(FoldPosture.UnfoldedFlat, FoldPosture.HalfOpenedFlex, FoldPosture.Cover),
            runtime.surfaceUpdates.map { it.posture },
        )
    }

    @Test
    fun flexSplitToggleChangesLayoutAndPersists() {
        val v = vm()
        v.onWindowChanged(flexWindow, 2184, 2000)
        assertTrue(v.state.value.layout is GameLayout.FlexSplit)
        v.setFlexSplitEnabled(false)
        assertEquals(GameLayout.FullScreen, v.state.value.layout)
        assertFalse(store.getBoolean(PostureViewModel.KEY_FLEX_SPLIT, true))
        assertFalse(vm().state.value.flexSplitEnabled)
    }

    @Test
    fun detachResetsDedupeSoReattachResendsGeometry() {
        val v = vm()
        v.onWindowChanged(flatWindow, 2184, 1968)
        v.setSurfaceAttached(true)
        v.setSurfaceAttached(false)
        v.setSurfaceAttached(true)
        assertEquals(2, runtime.surfaceUpdates.size)
    }

    @Test
    fun zeroSizedWindowNeverReachesNative() {
        val v = vm()
        v.setSurfaceAttached(true)
        v.onWindowChanged(flatWindow, 0, 0)
        assertTrue(runtime.surfaceUpdates.isEmpty())
    }
}
