package com.xenia.fold7.emulation

import android.content.pm.ActivityInfo
import com.xenia.fold7.nativebridge.NativeFallbackPolicy
import com.xenia.fold7.nativebridge.XeStatus
import com.xenia.fold7.nativebridge.fake.FakeRuntimeBridge
import com.xenia.fold7.testutil.FakeProfileSource
import com.xenia.fold7.testutil.MainDispatcherRule
import kotlinx.coroutines.Dispatchers
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class EmulationTest {
    @get:Rule val main = MainDispatcherRule()

    @get:Rule val tmp = TemporaryFolder()

    // ---- status decoding ----
    @Test
    fun statusDecodesStateAndLinkedBit() {
        assertEquals(CoreStatus(false, CoreState.Idle), CoreStatus.decode(0))
        assertEquals(CoreStatus(true, CoreState.Booting), CoreStatus.decode(0x101))
        assertEquals(CoreStatus(true, CoreState.Running), CoreStatus.decode(0x102))
        assertEquals(CoreStatus(true, CoreState.Paused), CoreStatus.decode(0x103))
        assertEquals(CoreStatus(true, CoreState.Stopping), CoreStatus.decode(0x104))
        assertEquals(CoreStatus(false, CoreState.Failed), CoreStatus.decode(5))
        assertEquals(CoreState.Unknown, CoreStatus.decode(0x1FF).state)
    }

    @Test
    fun descriptionsNameTheStateAndTheFailure() {
        assertEquals("Running", CoreStatus.decode(0x102).describe(""))
        assertEquals("Failed: no image", CoreStatus.decode(0x105).describe("no image"))
        assertEquals("Failed", CoreStatus.decode(0x105).describe(""))
        assertTrue(CoreStatus.decode(0).describe("").contains("does not contain the emulator core"))
        assertEquals("Idle", CoreStatus.decode(0x100).describe(""))
    }

    // ---- preset naming ----
    @Test
    fun presetFileNamesNeedAnEightDigitUppercaseHexId() {
        assertEquals("4D5307D5.config.toml", TitleLauncher.presetFileName("4D5307D5.toml"))
        assertNull(TitleLauncher.presetFileName("README.md"))
        assertNull(TitleLauncher.presetFileName("4d5307d5.toml"))
        assertNull(TitleLauncher.presetFileName("4D5307D.toml"))
        assertNull(TitleLauncher.presetFileName("4D5307D5A.toml"))
        assertNull(TitleLauncher.presetFileName("4D5307D5"))
    }

    // ---- launch result mapping ----
    @Test
    fun launchStatusMapsToAnOutcome() {
        assertEquals(LaunchOutcome.Launched, TitleLauncher.mapLaunch(XeStatus.OK) { error("not read") })
        assertEquals(LaunchOutcome.CoreNotLinked, TitleLauncher.mapLaunch(XeStatus.CORE_NOT_LINKED) { error("not read") })
        assertEquals(LaunchOutcome.Failed(XeStatus.IO_ERROR, "x"), TitleLauncher.mapLaunch(XeStatus.IO_ERROR) { "x" })
        assertEquals(LaunchOutcome.Failed(XeStatus.RESTART_REQUIRED, ""), TitleLauncher.mapLaunch(XeStatus.RESTART_REQUIRED) { "" })
    }

    @Test
    fun launchWritesPresetsAndPassesTheBaseProfile() {
        val rt = FakeRuntimeBridge()
        val dir = tmp.root.resolve("xenia/config")
        val launcher = TitleLauncher(rt, FakeProfileSource(), dir)
        dir.mkdirs()
        dir.resolve("4D5307D5.config.toml").writeText("stale")
        assertEquals(LaunchOutcome.Launched, launcher.launch("/games/a.iso"))
        assertEquals(listOf("4D5307D5.config.toml"), dir.list()!!.toList())
        assertEquals("[Profile]\ntitle_id = \"4D5307D5\"\n", dir.resolve("4D5307D5.config.toml").readText())
        assertEquals(listOf("/games/a.iso" to "[GPU]\nbase = true\n"), rt.launchRequests)
    }

    @Test
    fun aFailedLaunchCarriesTheNativeError() {
        val rt = FakeRuntimeBridge().apply { launchStatus = XeStatus.INVALID_ARG; lastErrorText = "bad path" }
        val out = TitleLauncher(rt, FakeProfileSource(), tmp.root.resolve("c")).launch("k")
        assertEquals(LaunchOutcome.Failed(XeStatus.INVALID_ARG, "bad path"), out)
        assertNull(rt.launched)
        assertEquals("Could not launch T (INVALID_ARG): bad path", TitleLauncher.describe("T", out))
    }

    // ---- view model ----
    @Test
    fun refreshShowsTheStateAndTheErrorOnlyWhenFailed() {
        val rt = FakeRuntimeBridge()
        val vm = EmulationViewModel(rt, Dispatchers.Unconfined)
        rt.coreStatusWord = 0x102
        rt.lastErrorText = "stale"
        vm.refresh()
        assertEquals(CoreState.Running, vm.state.value.status.state)
        assertEquals("", vm.state.value.error)
        rt.coreStatusWord = 0x105
        vm.refresh()
        assertEquals("stale", vm.state.value.error)
    }

    @Test
    fun stopMapsRestartRequiredToProcessRestartAndOkToLibrary() {
        assertEquals(ExitAction.RestartProcess, EmulationViewModel.exitFor(XeStatus.RESTART_REQUIRED))
        assertEquals(ExitAction.BackToLibrary, EmulationViewModel.exitFor(XeStatus.OK))
        assertNull(EmulationViewModel.exitFor(XeStatus.INTERNAL_ERROR))
        val rt = FakeRuntimeBridge().apply { stopStatus = XeStatus.RESTART_REQUIRED }
        val vm = EmulationViewModel(rt, Dispatchers.Unconfined)
        vm.stop()
        assertEquals(ExitAction.RestartProcess, vm.state.value.exit)
        vm.consumeExit()
        assertNull(vm.state.value.exit)
    }

    @Test
    fun aRefusedStopStaysOnTheScreenWithAMessage() {
        val rt = FakeRuntimeBridge().apply { stopStatus = XeStatus.INTERNAL_ERROR; lastErrorText = "busy" }
        val vm = EmulationViewModel(rt, Dispatchers.Unconfined)
        vm.stop()
        assertNull(vm.state.value.exit)
        assertEquals("Could not stop (INTERNAL_ERROR) busy", vm.state.value.message)
        assertFalse(vm.state.value.stopping)
    }

    // ---- lifecycle ----
    @Test
    fun theTitlePausesWhenTheActivityStopsAndResumesWhenItStarts() {
        val rt = FakeRuntimeBridge().apply { coreStatusWord = 0x102 }
        val p = TitlePauser(rt)
        p.onActivityStopped()
        p.onActivityStarted()
        p.onActivityStarted()
        assertEquals(listOf(true, false), rt.pausedCalls)
    }

    @Test
    fun nothingIsPausedOrResumedWhenNoTitleRuns() {
        val rt = FakeRuntimeBridge().apply { coreStatusWord = 0x100 }
        val p = TitlePauser(rt)
        p.onActivityStopped()
        p.onActivityStarted()
        assertTrue(rt.pausedCalls.isEmpty())
    }

    // ---- orientation ----
    @Test
    fun orientationIsLockedToSensorLandscapeThenRestored() {
        var current = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        val lock = OrientationLock({ current }, { current = it })
        lock.lock()
        lock.lock()
        assertEquals(ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE, current)
        lock.restore()
        assertEquals(ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED, current)
    }

    // ---- release fallback ----
    @Test
    fun onlyAReleaseBuildWithoutTheLibraryBlocks() {
        assertTrue(NativeFallbackPolicy.mustBlock(nativeLoaded = false, debuggable = false))
        assertFalse(NativeFallbackPolicy.mustBlock(nativeLoaded = false, debuggable = true))
        assertFalse(NativeFallbackPolicy.mustBlock(nativeLoaded = true, debuggable = false))
    }
}
