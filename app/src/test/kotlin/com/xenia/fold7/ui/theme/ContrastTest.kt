package com.xenia.fold7.ui.theme

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** FR-FOLD-7 / WCAG AA for the shell's design tokens. Re-runs automatically when tokens are swapped. */
class ContrastTest {
    private val c = DefaultTokens.dark.colors

    @Test
    fun mathMatchesWcagReferenceValues() {
        assertEquals(21.0, Contrast.ratio(0xFFFFFFFF, 0xFF000000), 0.001)
        assertEquals(1.0, Contrast.ratio(0xFF777777, 0xFF777777), 0.001)
        assertEquals(4.48, Contrast.ratio(0xFF777777, 0xFFFFFFFF), 0.01)
    }

    private fun assertText(name: String, fg: Long, bg: Long) =
        assertTrue("$name ${"%.2f".format(Contrast.ratio(fg, bg))}:1 < 4.5:1", Contrast.ratio(fg, bg) >= Contrast.AA_TEXT)

    @Test
    fun bodyTextMeetsAaOnEverySurface() {
        for ((bgName, bg) in listOf("background" to c.background, "surface" to c.surface, "surfaceVariant" to c.surfaceVariant)) {
            assertText("onSurface on $bgName", c.onSurface, bg)
            assertText("onSurfaceMuted on $bgName", c.onSurfaceMuted, bg)
            assertText("primary on $bgName", c.primary, bg)
            assertText("error on $bgName", c.error, bg)
        }
        assertText("onBackground", c.onBackground, c.background)
        assertText("onPrimary on primary", c.onPrimary, c.primary)
        assertText("onError on error", c.onError, c.error)
    }

    @Test
    fun statusBadgeTextMeetsAaOnBadgeFill() {
        assertText("verified", c.statusVerified, c.surfaceVariant)
        assertText("unverified", c.statusUnverified, c.surfaceVariant)
        assertText("mismatch", c.statusMismatch, c.surfaceVariant)
    }

    @Test
    fun outlinesMeetNonTextContrast() {
        for (bg in listOf(c.background, c.surface)) {
            assertTrue(Contrast.ratio(c.outline, bg) >= Contrast.AA_UI)
        }
        for (s in listOf(c.statusVerified, c.statusUnverified, c.statusMismatch)) {
            assertTrue(Contrast.ratio(s, c.surfaceVariant) >= Contrast.AA_UI)
        }
    }

    @Test
    fun touchTargetAtLeast48dp() = assertTrue(DefaultTokens.dark.minTouchTargetDp >= 48)
}
