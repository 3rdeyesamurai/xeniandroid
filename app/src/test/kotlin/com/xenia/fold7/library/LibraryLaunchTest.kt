package com.xenia.fold7.library

import com.xenia.fold7.nativebridge.XeStatus
import com.xenia.fold7.nativebridge.fake.FakeRuntimeBridge
import com.xenia.fold7.nativebridge.fake.FakeSafVfsBridge
import com.xenia.fold7.testutil.MainDispatcherRule
import kotlinx.coroutines.Dispatchers
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

class LibraryLaunchTest {
    @get:Rule val main = MainDispatcherRule()

    private val title = TitleEntry("Game.iso", "content://doc/game", 99L, TitleFormat.Iso)

    private class Gateway : TreePermissionGateway {
        override fun takePersistableRead(treeUri: String) {}

        override fun release(treeUri: String) {}

        override fun persistedTrees(): List<String> = emptyList()
    }

    private val lister = object : TreeLister {
        override fun children(parentUri: String?, treeUri: String): List<TreeNode> = emptyList()
    }

    private fun vm(fd: DetachableFd?, saf: FakeSafVfsBridge, runtime: FakeRuntimeBridge?) = LibraryViewModel(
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
        runtime,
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
        assertEquals("Launched Game.iso", v.state.value.message)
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
        val rt = object : com.xenia.fold7.nativebridge.RuntimeBridge by FakeRuntimeBridge() {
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
            rt,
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
