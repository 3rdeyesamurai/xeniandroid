package com.xenia.fold7.library

import com.xenia.fold7.emulation.LaunchOutcome
import com.xenia.fold7.emulation.TitleLauncher
import kotlinx.coroutines.flow.MutableStateFlow
import com.xenia.fold7.nativebridge.RuntimeBridge
import com.xenia.fold7.nativebridge.XeStatus
import com.xenia.fold7.nativebridge.fake.FakeRuntimeBridge
import com.xenia.fold7.nativebridge.fake.FakeSafVfsBridge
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

class LibraryLaunchTest {
    @get:Rule val main = MainDispatcherRule()

    @get:Rule val tmp = TemporaryFolder()

    private val title = TitleEntry("Game.iso", "content://doc/game", 99L, TitleFormat.Iso)

    private class Gateway : TreePermissionGateway {
        override fun takePersistableRead(treeUri: String) {}

        override fun release(treeUri: String) {}

        override fun persistedTrees(): List<String> = emptyList()
    }

    private val lister = object : TreeLister {
        override fun children(parentUri: String?, treeUri: String): List<TreeNode> = emptyList()
    }

    private fun launcher(rt: RuntimeBridge) = TitleLauncher(rt, FakeProfileSource(), tmp.root.resolve("xenia/config"))

    private fun vm(fd: DetachableFd?, saf: FakeSafVfsBridge, runtime: RuntimeBridge?) = LibraryViewModel(
        Gateway(),
        lister,
        SafFdHandoff(
            object : FileDescriptorSource {
                override fun open(uriKey: String) = fd

                override fun closeRaw(fd: Int) {}
            },
            saf,
        ),
        Dispatchers.Unconfined,
        runtime?.let(::launcher),
    )

    private val fd = object : DetachableFd {
        override val sizeBytes = 99L

        override fun detachFd() = 7

        override fun close() {}
    }

    @Test
    fun launchHandsTheFdToNativeThenStartsTheTitle() {
        val saf = FakeSafVfsBridge()
        val rt = FakeRuntimeBridge().apply { launchStatus = XeStatus.OK }
        val v = vm(fd, saf, rt)
        v.launchTitle(title)
        assertEquals(1, saf.registrations.size)
        assertEquals("content://doc/game", rt.launched)
        assertEquals("[GPU]\nbase = true\n", rt.launchRequests.single().second)
        assertEquals("Launched Game.iso", v.state.value.message)
        assertTrue(v.state.value.openEmulation)
        v.consumeLaunch()
        assertFalse(v.state.value.openEmulation)
    }

    @Test
    fun aLocalFileLaunchesByAbsolutePathWithoutSafRegistration() {
        val saf = FakeSafVfsBridge()
        val rt = FakeRuntimeBridge().apply { launchStatus = XeStatus.OK }
        val v = vm(null, saf, rt)
        v.launchTitle(TitleEntry("Local.iso", "/storage/emulated/0/Android/data/x/files/games/Local.iso", 5L, TitleFormat.Iso))
        assertTrue(saf.registrations.isEmpty())
        assertEquals("/storage/emulated/0/Android/data/x/files/games/Local.iso", rt.launched)
        assertTrue(v.state.value.openEmulation)
    }

    @Test
    fun aCoreFreeBuildSaysSoAndNeverOpensTheEmulationScreen() {
        val rt = FakeRuntimeBridge().apply { launchStatus = XeStatus.CORE_NOT_LINKED }
        val v = vm(fd, FakeSafVfsBridge(), rt)
        v.launchTitle(title)
        assertTrue(v.state.value.message!!.contains("does not contain the emulator core"))
        assertFalse(v.state.value.openEmulation)
    }

    @Test
    fun otherFailuresShowTheStatusAndTheNativeError() {
        val rt = FakeRuntimeBridge().apply { launchStatus = XeStatus.IO_ERROR; lastErrorText = "cannot open image" }
        val v = vm(fd, FakeSafVfsBridge(), rt)
        v.launchTitle(title)
        assertEquals("Could not launch Game.iso (IO_ERROR): cannot open image", v.state.value.message)
        assertFalse(v.state.value.openEmulation)
    }

    @Test
    fun anUnreadableTitleIsNeverLaunched() {
        val rt = FakeRuntimeBridge()
        val v = vm(null, FakeSafVfsBridge(), rt)
        v.launchTitle(title)
        assertNull(rt.launched)
        assertTrue(v.state.value.message!!.startsWith("Unreadable"))
    }

    @Test
    fun nativeRefusalIsShownWithItsStatus() {
        val rt = object : RuntimeBridge by FakeRuntimeBridge() {
            override fun launchTitle(uriKey: String, overrideToml: String) = XeStatus.NOT_INITIALIZED
        }
        val v = LibraryViewModel(
            Gateway(),
            lister,
            SafFdHandoff(
                object : FileDescriptorSource {
                    override fun open(uriKey: String) = fd

                    override fun closeRaw(fd: Int) {}
                },
                FakeSafVfsBridge(),
            ),
            Dispatchers.Unconfined,
            launcher(rt),
        )
        v.launchTitle(title)
        assertEquals("Could not launch Game.iso (NOT_INITIALIZED)", v.state.value.message)
    }

    @Test
    fun aSecondTapWhileTheFirstIsInFlightIsIgnored() {
        val saf = FakeSafVfsBridge()
        val rt = FakeRuntimeBridge().apply { launchStatus = XeStatus.OK }
        var release: (() -> Unit)? = null
        val queue = ArrayDeque<Runnable>()
        val dispatcher = object : kotlinx.coroutines.CoroutineDispatcher() {
            override fun dispatch(context: kotlin.coroutines.CoroutineContext, block: Runnable) {
                queue += block
            }
        }
        val v = LibraryViewModel(
            Gateway(),
            lister,
            SafFdHandoff(
                object : FileDescriptorSource {
                    override fun open(uriKey: String) = fd

                    override fun closeRaw(fd: Int) {}
                },
                saf,
            ),
            dispatcher,
            launcher(rt),
        )
        v.launchTitle(title)
        v.launchTitle(title)
        release = { while (queue.isNotEmpty()) queue.removeFirst().run() }
        release()
        assertEquals(1, saf.registrations.size)
        assertEquals(1, rt.launchRequests.size)
        assertTrue(v.state.value.openEmulation)
    }

    @Test
    fun aLaterResultNeverCancelsANavigationInProgress() {
        val rt = FakeRuntimeBridge().apply { launchStatus = XeStatus.OK }
        val v = vm(fd, FakeSafVfsBridge(), rt)
        v.launchTitle(title)
        assertTrue(v.state.value.openEmulation)
        rt.coreStatusWord = 0x100
        rt.launchStatus = XeStatus.IO_ERROR
        v.launchTitle(title)
        assertTrue("only consumeLaunch clears it", v.state.value.openEmulation)
        v.consumeLaunch()
        assertFalse(v.state.value.openEmulation)
    }

    @Test
    fun noHandoffStartsWhileATitleHoldsTheHost() {
        val saf = FakeSafVfsBridge()
        val rt = FakeRuntimeBridge().apply { launchStatus = XeStatus.OK; coreStatusWord = 0x102 }
        val v = vm(fd, saf, rt)
        v.launchTitle(title)
        v.prepareTitle(title)
        assertTrue(saf.registrations.isEmpty())
        assertTrue(rt.launchRequests.isEmpty())
        assertTrue(v.state.value.message!!.contains("already running"))
        assertFalse(v.state.value.openEmulation)
        rt.coreStatusWord = 0x105
        v.launchTitle(title)
        assertEquals(1, saf.registrations.size)
        assertTrue(v.state.value.openEmulation)
    }

    @Test
    fun aLooseXexFromAPickedFolderIsNeverLaunchedOrHandedOff() {
        val saf = FakeSafVfsBridge()
        val rt = FakeRuntimeBridge().apply { launchStatus = XeStatus.OK }
        val v = vm(fd, saf, rt)
        val xex = TitleEntry("default.xex", "content://doc/default", 5L, TitleFormat.Xex)
        v.launchTitle(xex)
        assertEquals(TitleScanner.XEX_NEEDS_FOLDER_NOTE, v.state.value.message)
        v.consumeMessage()
        v.prepareTitle(xex)
        assertEquals(TitleScanner.XEX_NEEDS_FOLDER_NOTE, v.state.value.message)
        assertTrue(saf.registrations.isEmpty())
        assertTrue(rt.launchRequests.isEmpty())
        v.launchTitle(TitleEntry("default.xex", "/games/g/default.xex", 5L, TitleFormat.Xex))
        assertEquals("/games/g/default.xex", rt.launched)
    }

    @Test
    fun withoutARuntimeLaunchSaysSo() {
        val v = vm(fd, FakeSafVfsBridge(), null)
        v.launchTitle(title)
        assertTrue(v.state.value.message!!.contains("not available"))
    }

    // ---- no launch before start-up has decided the Vulkan driver ----

    @Test
    fun launchIsDisabledAndRefusedUntilTheDriverStartupIsDecided() {
        val saf = FakeSafVfsBridge()
        val rt = FakeRuntimeBridge().apply { launchStatus = XeStatus.OK }
        val ready = MutableStateFlow(false)
        val v = LibraryViewModel(
            Gateway(),
            lister,
            SafFdHandoff(
                object : FileDescriptorSource {
                    override fun open(uriKey: String) = fd

                    override fun closeRaw(fd: Int) {}
                },
                saf,
            ),
            Dispatchers.Unconfined,
            TitleLauncher(rt, FakeProfileSource(), tmp.root.resolve("xenia/config")) { ready.value },
            driverReady = ready,
        )
        assertFalse(v.state.value.launchReady)
        v.launchTitle(title)
        assertEquals(TitleLauncher.DRIVER_NOT_READY_MESSAGE, v.state.value.message)
        assertTrue("no handoff either", saf.registrations.isEmpty())
        assertNull(rt.launched)
        assertFalse(v.state.value.openEmulation)
        ready.value = true
        assertTrue(v.state.value.launchReady)
        v.launchTitle(title)
        assertEquals("content://doc/game", rt.launched)
        assertTrue(v.state.value.openEmulation)
    }

    @Test
    fun theLauncherItselfRefusesBeforeAnyNativeCallUntilTheDriverIsReady() {
        val rt = FakeRuntimeBridge().apply { launchStatus = XeStatus.OK }
        var ready = false
        val l = TitleLauncher(rt, FakeProfileSource(), tmp.root.resolve("xenia/config")) { ready }
        assertEquals(LaunchOutcome.DriverNotReady, l.launch("/games/a.iso"))
        assertTrue(rt.launchRequests.isEmpty())
        assertFalse("presets are not even written", tmp.root.resolve("xenia/config").exists())
        assertEquals(TitleLauncher.DRIVER_NOT_READY_MESSAGE, TitleLauncher.describe("A", LaunchOutcome.DriverNotReady))
        ready = true
        assertEquals(LaunchOutcome.Launched, l.launch("/games/a.iso"))
    }
}
