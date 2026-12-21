package com.xenia.fold7.nativebridge

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class XeStatusTest {
    @Test
    fun codesMatchTheFfiContractTable() {
        val expected = mapOf(
            XeStatus.OK to 0, XeStatus.INVALID_ARG to -1, XeStatus.NOT_INITIALIZED to -2, XeStatus.ALREADY_INITIALIZED to -3,
            XeStatus.OUT_OF_MEMORY to -4, XeStatus.IO_ERROR to -5, XeStatus.PERMISSION_DENIED to -6, XeStatus.JIT_WX_MAPPING_DENIED to -7,
            XeStatus.DRIVER_SHA_MISMATCH to -8, XeStatus.DRIVER_ZIP_UNSAFE to -9, XeStatus.DRIVER_ELF_INVALID to -10,
            XeStatus.DRIVER_LOAD_FAILED to -11, XeStatus.CACHE_CORRUPT to -12, XeStatus.CACHE_STORAGE_LOW to -13,
            XeStatus.RING_FULL to -14, XeStatus.RING_EMPTY to -15, XeStatus.AUDIO_STREAM_DISCONNECTED to -16,
            XeStatus.UNSUPPORTED_PLATFORM_API to -17, XeStatus.CORE_NOT_LINKED to -18, XeStatus.RESTART_REQUIRED to 1,
            XeStatus.INTERNAL_ERROR to -99,
        )
        assertEquals(XeStatus.entries.size, expected.size)
        for ((s, code) in expected) {
            assertEquals(code, s.code)
            assertEquals(s, XeStatus.fromCode(code))
        }
    }

    @Test
    fun unknownCodesFailClosed() {
        assertEquals(XeStatus.INTERNAL_ERROR, XeStatus.fromCode(-1234))
        assertTrue(XeStatus.OK.isOk)
        assertTrue(!XeStatus.RING_FULL.isOk)
    }

    @Test
    fun driverVerifyStatusCodesMatchTheCxxEnum() {
        assertEquals(listOf(0, 1, 2), DriverVerifyStatus.entries.map { it.code })
        assertEquals(DriverVerifyStatus.Mismatch, DriverVerifyStatus.fromCode(99)) // unknown fails closed
    }
}
