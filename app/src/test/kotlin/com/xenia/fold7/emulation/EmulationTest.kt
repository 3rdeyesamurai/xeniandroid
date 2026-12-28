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

    @Test
    fun overlayFadesOnlyWhileTheTitleRunsNormally() {
        val running = EmulationUiState(status = CoreStatus.decode(0x102))
        assertTrue(running.overlayMayFade)
        assertFalse(running.copy(stopping = true).overlayMayFade)
        assertFalse(running.copy(message = "Could not stop").overlayMayFade)
        for (raw in listOf(0x100, 0x101, 0x103, 0x104, 0x105)) {
            assertFalse(EmulationUiState(status = CoreStatus.decode(raw)).overlayMayFade)
        }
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
    fun launchWritesMissingPresetsAndPassesTheBaseProfile() {
        val rt = FakeRuntimeBridge().apply { launchStatus = XeStatus.OK }
        val dir = tmp.root.resolve("xenia/config")
        val launcher = TitleLauncher(rt, FakeProfileSource(), dir)
        assertEquals(LaunchOutcome.Launched, launcher.launch("/games/a.iso"))
        assertEquals(listOf("4D5307D5.config.toml", "4D5307D5.shipped.toml"), dir.list()!!.sorted())
        assertEquals("[Profile]\ntitle_id = \"4D5307D5\"\n", dir.resolve("4D5307D5.config.toml").readText())
        assertEquals(listOf("/games/a.iso" to "[GPU]\nbase = true\n"), rt.launchRequests)
    }

    @Test
    fun anUpdateReplacesAnUntouchedPresetAndKeepsAnEditedOne() {
        val rt = FakeRuntimeBridge().apply { launchStatus = XeStatus.OK }
        val dir = tmp.root.resolve("xenia/config")
        val launcher = TitleLauncher(rt, FakeProfileSource(), dir)
        val preset = dir.resolve("4D5307D5.config.toml")
        val shipped = dir.resolve("4D5307D5.shipped.toml")
        launcher.launch("/games/a.iso")
        val bundled = preset.readText()

        preset.writeText("older bundled text")
        shipped.writeText("older bundled text")
        launcher.launch("/games/a.iso")
        assertEquals(bundled, preset.readText())
        assertEquals(bundled, shipped.readText())

        preset.writeText("edited by the user")
        launcher.launch("/games/a.iso")
        assertEquals("edited by the user", preset.readText())
        assertEquals(2, dir.list()!!.size)
    }

    @Test
    fun aPresetWithNoRecordIsReplacedAndItsContentKeptAsABackup() {
        val rt = FakeRuntimeBridge().apply { launchStatus = XeStatus.OK }
        val dir = tmp.root.resolve("xenia/config")
        dir.mkdirs()
        dir.resolve("4D5307D5.config.toml").writeText("from an older app")
        TitleLauncher(rt, FakeProfileSource(), dir).launch("/games/a.iso")
        assertEquals("[Profile]\ntitle_id = \"4D5307D5\"\n", dir.resolve("4D5307D5.config.toml").readText())
        assertEquals("from an older app", dir.resolve("4D5307D5.config.toml.bak").readText())
    }

    @Test
    fun aLaunchIsOnlyStartedFromAnIdleOrFailedHost() {
        val rt = FakeRuntimeBridge()
        val launcher = TitleLauncher(rt, FakeProfileSource(), tmp.root.resolve("c"))
        for ((word, expected) in listOf(0x100 to true, 0x105 to true, 0x101 to false, 0x102 to false, 0x103 to false, 0x104 to false)) {
            rt.coreStatusWord = word
            assertEquals("status 0x${word.toString(16)}", expected, launcher.canStart())
        }
    }

    @Test
    fun theFakeCoreRefusesALaunchUnlessToldOtherwise() {
        val rt = FakeRuntimeBridge()
        val out = TitleLauncher(rt, FakeProfileSource(), tmp.root.resolve("c")).launch("k")
        assertEquals(LaunchOutcome.CoreNotLinked, out)
        assertNull(rt.launched)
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
    fun aTitleThatExitedByItselfShowsTheReasonAndTheRestartHint() {
        val rt = FakeRuntimeBridge().apply { coreStatusWord = 0x104; lastErrorText = "The title exited" }
        val vm = EmulationViewModel(rt, Dispatchers.Unconfined)
        vm.refresh()
        assertEquals("The title exited", vm.state.value.error)
        assertEquals("The title exited. Tap Stop to restart the app.", vm.state.value.status.describe(vm.state.value.error))
        assertEquals("Stopping", CoreStatus.decode(0x104).describe(""))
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
    fun aPauseWishedForWhileBootingIsAppliedOnceTheTitleRuns() {
        val rt = FakeRuntimeBridge().apply { coreStatusWord = 0x101 }
        val polls = mutableListOf<Runnable>()
        val p = TitlePauser(rt) { polls += it }
        p.onActivityStopped()
        assertTrue("the host would reject a pause while booting", rt.pausedCalls.isEmpty())
        assertEquals(1, polls.size)
        polls.removeAt(0).run()
        assertTrue(rt.pausedCalls.isEmpty())
        assertEquals("keeps polling while booting", 1, polls.size)
        rt.coreStatusWord = 0x102
        polls.removeAt(0).run()
        assertEquals(listOf(true), rt.pausedCalls)
        assertTrue(polls.isEmpty())
        p.onActivityStarted()
        assertEquals(listOf(true, false), rt.pausedCalls)
    }

    @Test
    fun aBootingWishIsDroppedWhenTheActivityStartsAgain() {
        val rt = FakeRuntimeBridge().apply { coreStatusWord = 0x101 }
        val polls = mutableListOf<Runnable>()
        val p = TitlePauser(rt) { polls += it }
        p.onActivityStopped()
        p.onActivityStarted()
        rt.coreStatusWord = 0x102
        polls.removeAt(0).run()
        assertTrue(rt.pausedCalls.isEmpty())
    }

    @Test
    fun aBootingWishIsDroppedWhenTheTitleFails() {
        val rt = FakeRuntimeBridge().apply { coreStatusWord = 0x101 }
        val polls = mutableListOf<Runnable>()
        val p = TitlePauser(rt) { polls += it }
        p.onPlayHidden()
        rt.coreStatusWord = 0x105
        polls.removeAt(0).run()
        assertTrue(polls.isEmpty())
        assertTrue(rt.pausedCalls.isEmpty())
    }

    @Test
    fun leavingPlayPausesTheTitleAndReturningResumesIt() {
        val rt = FakeRuntimeBridge().apply { coreStatusWord = 0x102 }
        val p = TitlePauser(rt)
        p.onPlayHidden()
        p.onPlayShown()
        p.onPlayShown()
        assertEquals(listOf(true, false), rt.pausedCalls)
    }

    @Test
    fun showingPlayDoesNotResumeATitleTheActivityPausedAndTheReverse() {
        val rt = FakeRuntimeBridge().apply { coreStatusWord = 0x102 }
        val p = TitlePauser(rt)
        p.onActivityStopped()
        rt.coreStatusWord = 0x103
        p.onPlayShown()
        assertEquals(listOf(true), rt.pausedCalls)
        p.onActivityStarted()
        assertEquals(listOf(true, false), rt.pausedCalls)

        val rt2 = FakeRuntimeBridge().apply { coreStatusWord = 0x102 }
        val q = TitlePauser(rt2)
        q.onPlayHidden()
        rt2.coreStatusWord = 0x103
        q.onActivityStopped()
        q.onActivityStarted()
        assertEquals("the tab pause still holds", listOf(true), rt2.pausedCalls)
        q.onPlayShown()
        assertEquals(listOf(true, false), rt2.pausedCalls)
    }

    @Test
    fun aTitleSomeoneElsePausedIsNeverResumedByThePauser() {
        val rt = FakeRuntimeBridge().apply { coreStatusWord = 0x103 }
        val p = TitlePauser(rt)
        p.onPlayHidden()
        p.onPlayShown()
        assertTrue(rt.pausedCalls.isEmpty())
    }

    @Test
    fun hidingAgainWhileAResumeIsStillInFlightPausesTheTitleAgain() {
        val rt = FakeRuntimeBridge().apply { coreStatusWord = 0x102 }
        val p = TitlePauser(rt)
        p.onPlayHidden()
        rt.coreStatusWord = 0x103
        p.onPlayShown()
        // the host still reports Paused: the resume has not completed yet
        p.onPlayHidden()
        assertEquals(listOf(true, false, true), rt.pausedCalls)
        p.onPlayShown()
        assertEquals(listOf(true, false, true, false), rt.pausedCalls)
    }

    @Test
    fun pauseReasonsOfATitleThatEndedDoNotBlockTheNextTitle() {
        val rt = FakeRuntimeBridge().apply { coreStatusWord = 0x102 }
        val p = TitlePauser(rt)
        p.onActivityStopped()
        rt.coreStatusWord = 0x105
        p.onPlayHidden()
        rt.coreStatusWord = 0x102
        p.onPlayHidden()
        p.onPlayShown()
        assertEquals(listOf(true, true, false), rt.pausedCalls)
    }

    @Test
    fun theFakeHostRejectsAPauseUnlessRunningOrPaused() {
        val rt = FakeRuntimeBridge()
        for ((word, ok) in listOf(0x100 to false, 0x101 to false, 0x102 to true, 0x103 to true, 0x104 to false, 0x105 to false)) {
            rt.coreStatusWord = word
            assertEquals(ok, rt.setPaused(true) == XeStatus.OK)
        }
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
