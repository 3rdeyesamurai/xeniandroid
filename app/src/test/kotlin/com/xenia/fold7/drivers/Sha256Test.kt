package com.xenia.fold7.drivers

import java.io.ByteArrayInputStream
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class Sha256Test {
    @Test
    fun knownVectors() {
        assertEquals("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad", Sha256.hexOf("abc".toByteArray()))
        assertEquals("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855", Sha256.hexOf(ByteArray(0)))
    }

    @Test
    fun streamingMatchesOneShotAcrossChunkBoundaries() {
        val data = ByteArray(64 * 1024 * 3 + 17) { (it * 31).toByte() }
        assertEquals(Sha256.hexOf(data), Sha256.hexOf(ByteArrayInputStream(data)))
    }

    @Test
    fun hexValidationAndCaseInsensitiveMatch() {
        val h = Sha256.hexOf("x".toByteArray())
        assertTrue(Sha256.isValidHex(h))
        assertFalse(Sha256.isValidHex(h.dropLast(1)))
        assertFalse(Sha256.isValidHex("g".repeat(64)))
        assertTrue(Sha256.matches(h, h.uppercase()))
        assertFalse(Sha256.matches(h, Sha256.hexOf("y".toByteArray())))
    }
}
