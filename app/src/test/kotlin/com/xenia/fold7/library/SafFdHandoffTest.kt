package com.xenia.fold7.library

import android.content.Intent
import com.xenia.fold7.nativebridge.SafVfsBridge
import com.xenia.fold7.nativebridge.XeStatus
import com.xenia.fold7.nativebridge.fake.FakeSafVfsBridge
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class SafFdHandoffTest {
    private class FakeFd(override val sizeBytes: Long, val rawFd: Int) : DetachableFd {
        var detached = false
        var closed = false

        override fun detachFd(): Int {
            check(!closed) { "must not detach a closed fd" }
            detached = true
            return rawFd
        }

        override fun close() {
            closed = true
        }
    }

    private class FakeSource(val files: Map<String, FakeFd>) : FileDescriptorSource {
        val closedRaw = mutableListOf<Int>()

        override fun open(uriKey: String): DetachableFd? = files[uriKey]

        override fun closeRaw(fd: Int) {
            closedRaw += fd
        }
    }

    private val uri = "content://tree/doc/game.iso"

    @Test
    fun detachesTheFdAndRegistersItWithSizeAndKey_neverClosingIt() {
        val fd = FakeFd(7_000_000_000L, rawFd = 91)
        val bridge = FakeSafVfsBridge()
        val source = FakeSource(mapOf(uri to fd))
        val r = SafFdHandoff(source, bridge).handOff(uri)
        assertEquals(HandoffResult.Registered(uri, 7_000_000_000L), r)
        assertEquals(listOf(FakeSafVfsBridge.Registration(uri, 91, 7_000_000_000L)), bridge.registrations)
        assertTrue(fd.detached)
        assertEquals("ownership moved to native: the JVM must not close the fd", false, fd.closed)
        assertTrue(source.closedRaw.isEmpty())
    }

    @Test
    fun largeSizesSurviveTheLongToNativeCrossing() {
        val size = 12L * 1024 * 1024 * 1024
        val bridge = FakeSafVfsBridge()
        SafFdHandoff(FakeSource(mapOf(uri to FakeFd(size, 5))), bridge).handOff(uri)
        assertEquals(size, bridge.registrations.single().sizeBytes)
    }

    @Test
    fun unopenableDocumentNeverReachesNative() {
        val bridge = FakeSafVfsBridge()
        assertEquals(HandoffResult.OpenFailed(uri), SafFdHandoff(FakeSource(emptyMap()), bridge).handOff(uri))
        assertTrue(bridge.registrations.isEmpty())
    }

    @Test
    fun unknownSizeClosesTheWrapperInsteadOfDetaching() {
        val fd = FakeFd(-1, 12)
        val bridge = FakeSafVfsBridge()
        assertEquals(HandoffResult.SizeUnknown(uri), SafFdHandoff(FakeSource(mapOf(uri to fd)), bridge).handOff(uri))
        assertTrue(fd.closed)
        assertEquals(false, fd.detached)
        assertTrue(bridge.registrations.isEmpty())
    }

    @Test
    fun nativeRejectionIsReportedAndFdStaysWithNative() {
        val fd = FakeFd(10, 33)
        val source = FakeSource(mapOf(uri to fd))
        val bridge = FakeSafVfsBridge(registerStatus = XeStatus.IO_ERROR)
        assertEquals(HandoffResult.NativeRejected(uri, XeStatus.IO_ERROR), SafFdHandoff(source, bridge).handOff(uri))
        assertTrue("contract: ownership transfers with the call, JVM never closes", source.closedRaw.isEmpty())
    }

    @Test
    fun missingNativeLibraryClosesTheRawFdSoItCannotLeak() {
        val fd = FakeFd(10, 44)
        val source = FakeSource(mapOf(uri to fd))
        val throwing = object : SafVfsBridge {
            override fun registerFd(uriKey: String, detachedFd: Int, sizeBytes: Long): XeStatus = throw UnsatisfiedLinkError("no lib")

            override fun unregisterFd(uriKey: String) = XeStatus.OK
        }
        assertEquals(HandoffResult.BridgeUnavailable(uri), SafFdHandoff(source, throwing).handOff(uri))
        assertEquals(listOf(44), source.closedRaw)
    }

    @Test
    fun releaseForwardsToNativeUnregister() {
        val bridge = FakeSafVfsBridge()
        SafFdHandoff(FakeSource(emptyMap()), bridge).release(uri)
        assertEquals(listOf(uri), bridge.unregistered)
    }

    @Test
    fun pickerRequestsReadOnlyPersistablePrefixGrantsAndNeverWrite() {
        assertEquals(Intent.ACTION_OPEN_DOCUMENT_TREE, TreePickerSpec.ACTION)
        val f = TreePickerSpec.FLAGS
        assertTrue(f and Intent.FLAG_GRANT_READ_URI_PERMISSION != 0)
        assertTrue(f and Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION != 0)
        assertTrue(f and Intent.FLAG_GRANT_PREFIX_URI_PERMISSION != 0)
        assertEquals(0, f and Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
        assertEquals(Intent.FLAG_GRANT_READ_URI_PERMISSION, TreePickerSpec.TAKE_FLAGS)
    }
}
