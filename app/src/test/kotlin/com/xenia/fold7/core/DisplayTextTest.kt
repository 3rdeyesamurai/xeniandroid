package com.xenia.fold7.core

import com.xenia.fold7.nativebridge.VulkanDriverProbe
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class DisplayTextTest {
    @Test
    fun controlAndFormatCharactersAreDropped() {
        assertEquals("Turnip A8xx", DisplayText.clean("Turnip\u0000 A8xx\u0007\r\n"))
        assertEquals("gpj.exe", DisplayText.clean("gpj\u202E.exe"))
        assertEquals("ab", DisplayText.clean("a\u200B\u200D\u2066\uFEFFb"))
    }

    @Test
    fun ordinaryTextIncludingAccentsAndEmojiIsKept() {
        val s = "Mesa Turnip \u00e9t\u00e9 \uD83D\uDE80 (Adreno\u2122 830) \u00b7 v26"
        assertEquals(s, DisplayText.clean(s))
    }

    @Test
    fun probeStringsFromTheDriverAreCleaned() {
        val p = VulkanDriverProbe.parse(
            "{\"driver_id\":18,\"driver_name\":\"turnip\\u202e Mesa\",\"driver_info\":\"Mesa\\u0000 26\",\"device_name\":\"Adreno\\u200b 830\"}",
        )!!
        assertEquals("turnip Mesa", p.driverName)
        assertEquals("Mesa 26", p.driverInfo)
        assertEquals("Adreno 830", p.deviceName)
    }

    @Test
    fun aDriverNameMadeOnlyOfInvisibleCharactersReportsNoDriver() {
        val p = VulkanDriverProbe.parse("{\"driver_id\":18,\"driver_name\":\"\\u202e\\u200b\",\"error_code\":-11}")!!
        assertFalse(p.reportsDriver)
    }
}
