package com.xenia.fold7.library

import com.xenia.fold7.emulation.TitleLauncher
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
        val rt = FakeRuntimeBridge()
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
        val rt = FakeRuntimeBridge()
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
    fun withoutARuntimeLaunchSaysSo() {
        val v = vm(fd, FakeSafVfsBridge(), null)
        v.launchTitle(title)
        assertTrue(v.state.value.message!!.contains("not available"))
    }
}
