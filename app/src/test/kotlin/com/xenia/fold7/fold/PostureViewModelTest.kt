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
        v.onWindowChanged(flexWindow, 2184, 2000, density = 1f)
        assertTrue(runtime.surfaceUpdates.isEmpty())
        assertEquals(FoldPosture.HalfOpenedFlex, v.state.value.posture)
    }

    @Test
    fun attachingASurfacePushesCurrentGeometry() {
        val v = vm()
        v.onWindowChanged(flatWindow, 2184, 1968, density = 1f)
        v.setViewport(2176, 1224)
        v.setSurfaceAttached(true)
        assertEquals(listOf(SurfaceUpdate(2176, 1224, FoldPosture.UnfoldedFlat, true)), runtime.surfaceUpdates)
    }

    @Test
    fun postureChangesWhileAttachedPushOneUpdateEach_withoutDuplicates() {
        val v = vm()
        v.setSurfaceAttached(true)
        v.setViewport(1920, 1080)
        v.onWindowChanged(flatWindow, 2184, 1968, density = 1f)
        v.onWindowChanged(flatWindow, 2184, 1968, density = 1f) // identical: deduplicated
        v.onWindowChanged(flexWindow, 2184, 1968, density = 1f)
        v.onWindowChanged(coverWindow, 1080, 2520, density = 1f)
        assertEquals(
            listOf(FoldPosture.UnfoldedFlat, FoldPosture.HalfOpenedFlex, FoldPosture.Cover),
            runtime.surfaceUpdates.map { it.posture },
        )
    }

    @Test
    fun flexSplitToggleChangesLayoutAndPersists() {
        val v = vm()
        v.onWindowChanged(flexWindow, 2184, 2000, density = 1f)
        assertTrue(v.state.value.layout is GameLayout.FlexSplit)
        v.setFlexSplitEnabled(false)
        assertEquals(GameLayout.FullScreen, v.state.value.layout)
        assertFalse(store.getBoolean(PostureViewModel.KEY_FLEX_SPLIT, true))
        assertFalse(vm().state.value.flexSplitEnabled)
    }

    @Test
    fun detachResetsDedupeSoReattachResendsGeometry() {
        val v = vm()
        v.onWindowChanged(flatWindow, 2184, 1968, density = 1f)
        v.setViewport(2176, 1224)
        v.setSurfaceAttached(true)
        v.setSurfaceAttached(false)
        v.setSurfaceAttached(true)
        assertEquals(2, runtime.surfaceUpdates.size)
    }

    @Test
    fun zeroSizedWindowNeverReachesNative() {
        val v = vm()
        v.setSurfaceAttached(true)
        v.onWindowChanged(flatWindow, 0, 0, density = 1f)
        assertTrue(runtime.surfaceUpdates.isEmpty())
    }

    @Test
    fun aSurfaceReleaseReachesNativeEvenWhenTheViewportIsEmpty() {
        val v = vm()
        v.setSurfaceAttached(true)
        v.setViewport(1920, 1080)
        // Surface has no public no-arg constructor and is only a token here, so allocate it without running a constructor.
        val unsafe = sun.misc.Unsafe::class.java.getDeclaredField("theUnsafe").apply { isAccessible = true }.get(null) as sun.misc.Unsafe
        val surface = unsafe.allocateInstance(android.view.Surface::class.java) as android.view.Surface
        v.setSurface(surface)
        assertEquals(surface, runtime.surfaceUpdates.last().surface)
        val sent = runtime.surfaceUpdates.size
        v.setViewport(0, 0)
        assertEquals(sent, runtime.surfaceUpdates.size)
        v.setSurface(null)
        assertEquals(sent + 1, runtime.surfaceUpdates.size)
        assertEquals(null, runtime.surfaceUpdates.last().surface)
    }

    @Test
    fun theViewportNotTheWindowSizeIsWhatNativeReceives() {
        val v = vm()
        v.setSurfaceAttached(true)
        v.onWindowChanged(coverWindow, 2520, 1080, density = 1f)
        assertTrue(runtime.surfaceUpdates.isEmpty()) // no viewport reported yet
        v.setViewport(1920, 1080)
        assertEquals(listOf(1920 to 1080), runtime.surfaceUpdates.map { it.widthPx to it.heightPx })
    }
}
