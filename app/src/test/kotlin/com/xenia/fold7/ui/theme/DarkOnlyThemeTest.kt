package com.xenia.fold7.ui.theme

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** ED locks 1 and 5: dark-only theme, Verified is CVD-safe blue (#6EC3FF), status badges pass AA on their own fill. */
class DarkOnlyThemeTest {
    private fun Color.argb(): Long = toArgb().toLong() and 0xFFFFFFFFL

    private val kotlinMain = File("src/main/kotlin")

    private fun codeWithoutComments(f: File) = f.readText()
        .replace(Regex("/\\*.*?\\*/", RegexOption.DOT_MATCHES_ALL), "")
        .replace(Regex("//[^\\n]*"), "")

    @Test
    fun verifiedIsBlueEverywhere() {
        assertEquals(0xFF6EC3FFL, DefaultTokens.dark.colors.statusVerified)
        assertEquals(0xFF6EC3FFL, XeniaPalette.blue.argb())
        assertEquals(0xFF6EC3FFL, XeniaDriverStatus.verified.fg.argb())
        assertEquals(0xFF6EC3FFL, XeniaDriverStatus.verified.onContainer.argb())
    }

    @Test
    fun statusTokensAgreeWithGeneratedStatusStyles() {
        val c = DefaultTokens.dark.colors
        assertEquals(c.statusUnverified, XeniaDriverStatus.unverified.fg.argb())
        assertEquals(c.statusMismatch, XeniaDriverStatus.mismatch.fg.argb())
    }

    @Test
    fun materialSchemeAgreesWithShellTokens() {
        val c = DefaultTokens.dark.colors
        val s = XeniaDarkColorScheme
        assertEquals(c.background, s.background.argb())
        assertEquals(c.primary, s.primary.argb())
        assertEquals(c.onPrimary, s.onPrimary.argb())
        assertEquals(c.error, s.error.argb())
        assertEquals(c.onError, s.onError.argb())
        assertEquals(c.outline, s.outline.argb())
        assertEquals(c.onSurface, s.onSurface.argb())
        assertEquals(c.onSurfaceMuted, s.onSurfaceVariant.argb())
    }

    @Test
    fun everyDriverStatusBadgePassesAaOnItsOwnContainer() {
        for (s in XeniaDriverStatus.all) {
            val ratio = Contrast.ratio(s.onContainer.argb(), s.container.argb())
            assertTrue("${s.label} text ${"%.2f".format(ratio)}:1", ratio >= Contrast.AA_TEXT)
            val border = Contrast.ratio(s.border.argb(), s.container.argb())
            assertTrue("${s.label} border ${"%.2f".format(border)}:1", border >= Contrast.AA_UI)
        }
    }

    @Test
    fun themeNeverFollowsTheSystemOrUsesDynamicColour() {
        val banned = Regex("""isSystemInDarkTheme|lightColorScheme|dynamicLightColorScheme|dynamicDarkColorScheme|dynamicColorScheme""")
        val offenders = kotlinMain.walkTopDown().filter { it.extension == "kt" && banned.containsMatchIn(codeWithoutComments(it)) }.toList()
        assertEquals("Dark-only theme (ED lock 1)", emptyList<File>(), offenders)
    }

    @Test
    fun systemBarsAreAlwaysDarkStyled() {
        val text = codeWithoutComments(File("src/main/kotlin/com/xenia/fold7/MainActivity.kt"))
        assertTrue(text.contains("SystemBarStyle.dark"))
        assertFalse("auto() follows the system theme and would draw dark icons on a dark UI", text.contains("SystemBarStyle.auto"))
        assertFalse("bare enableEdgeToEdge() defaults to auto()", Regex("""enableEdgeToEdge\(\s*\)""").containsMatchIn(text))
    }
}
