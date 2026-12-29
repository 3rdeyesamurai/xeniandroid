package com.xenia.fold7.ui.theme

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import com.xenia.fold7.telemetry.HUD_PILL_FILL
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * FR-FOLD-7 / WCAG AA for text on the translucent glass. Every glass is checked over the darkest (black app backdrop) and
 * lightest (white game video under the in-game overlay) plausible backdrop, at both gradient ends, with and without sheen.
 */
class GlassContrastTest {
    private fun Color.argb(): Long = toArgb().toLong() and 0xFFFFFFFFL

    private val c = DefaultTokens.dark.colors
    private val backdrops = mapOf("black" to 0xFF000000L, "white" to 0xFFFFFFFFL)

    private fun glassFills(tone: GlassTone, backdrop: Long): List<Long> = listOf(tone.top, tone.bottom).flatMap { fill ->
        val base = Contrast.over(fill, backdrop)
        listOf(base, Contrast.over(XeniaGlass.SHEEN, base))
    }

    private fun assertRatio(name: String, fg: Long, bg: Long, min: Double) {
        val r = Contrast.ratio(fg, bg)
        assertTrue("$name ${"%.2f".format(r)}:1 < $min:1 on #${"%08X".format(bg)}", r >= min)
    }

    @Test
    fun overBlendsInSrgb() {
        assertEquals(0xFF808080L, Contrast.over(0x80FFFFFFL, 0xFF000000L))
        assertEquals(0xFF123456L, Contrast.over(0xFF123456L, 0xFFFFFFFFL))
        assertEquals(0xFFABCDEFL, Contrast.over(0x00000000L, 0xFFABCDEFL))
    }

    @Test
    fun shellTextMeetsAaOnEveryGlass() {
        val text = mapOf(
            "onSurface" to c.onSurface,
            "onSurfaceMuted" to c.onSurfaceMuted,
            "primary" to c.primary,
            "error" to c.error,
        )
        for (tone in GlassTone.entries) for ((bdName, bd) in backdrops) for (fill in glassFills(tone, bd)) {
            for ((name, fg) in text) assertRatio("$name on $tone glass over $bdName", fg, fill, Contrast.AA_TEXT)
        }
    }

    @Test
    fun schemeTextColoursMatchTheTestedTokens() {
        assertEquals(c.onSurfaceMuted, XeniaDarkColorScheme.onSurfaceVariant.argb())
        assertEquals(XeniaGlass.ACCENT, XeniaDarkColorScheme.primary.argb())
    }

    @Test
    fun selectedNavItemMeetsAa() {
        for ((bdName, bd) in backdrops) for (fill in glassFills(GlassTone.Overlay, bd)) {
            assertRatio("selected nav label over $bdName", c.primary, Contrast.over(XeniaGlass.SELECTED_FILL, fill), Contrast.AA_TEXT)
        }
    }

    @Test
    fun hudTextMeetsAaOverAnyGameFrame() {
        for ((bdName, bd) in backdrops) for (fill in glassFills(GlassTone.Overlay, bd)) {
            for (bg in listOf(fill, Contrast.over(HUD_PILL_FILL, fill))) {
                assertRatio("HUD text over $bdName", XeniaHud.text.argb(), bg, Contrast.AA_TEXT)
                assertRatio("HUD muted text over $bdName", XeniaHud.textMuted.argb(), bg, Contrast.AA_TEXT)
            }
        }
        for (s in XeniaGovernorTier.all) {
            assertRatio("thermal pill ${s.label}", s.onContainer.argb(), s.container.argb(), Contrast.AA_TEXT)
            assertRatio("thermal pill label on ${s.label}", XeniaHud.textMuted.argb(), s.container.argb(), Contrast.AA_TEXT)
        }
    }

    @Test
    fun textDirectlyOnTheBackdropBloomMeetsAa() {
        val brightest = Contrast.over(XeniaGlass.BACKDROP_GLOW, 0xFF000000L)
        assertRatio("onBackground on bloom", c.onBackground, brightest, Contrast.AA_TEXT)
        assertRatio("muted on bloom", c.onSurfaceMuted, brightest, Contrast.AA_TEXT)
        assertRatio("primary on bloom", c.primary, brightest, Contrast.AA_TEXT)
    }

    @Test
    fun neonEdgeAndFocusRingMeetNonTextContrast() {
        val black = 0xFF000000L
        assertRatio("glass edge on black", Contrast.over(XeniaGlass.EDGE_TOP, black), black, Contrast.AA_UI)
        val surfaces = listOf(
            XeniaSurface.lowest, XeniaSurface.base, XeniaSurface.containerLow, XeniaSurface.container,
            XeniaSurface.containerHigh, XeniaSurface.containerHighest, XeniaSurface.bright,
        ).map { it.argb() } + GlassTone.entries.flatMap { glassFills(it, black) }
        for (bg in surfaces) assertRatio("focus ring", XeniaFocus.ring.argb(), bg, Contrast.AA_UI)
    }
}
