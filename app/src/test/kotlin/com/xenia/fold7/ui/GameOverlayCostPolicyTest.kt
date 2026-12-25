package com.xenia.fold7.ui

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The overlays drawn over the running game stay cheap: no blur/RenderEffect and no never-ending animation. */
class GameOverlayCostPolicyTest {
    private val overGame = listOf(
        "src/main/kotlin/com/xenia/fold7/emulation",
        "src/main/kotlin/com/xenia/fold7/telemetry",
        "src/main/kotlin/com/xenia/fold7/ui/components",
        "src/main/kotlin/com/xenia/fold7/ui/theme",
    ).map(::File)

    private fun kotlinFiles(dir: File) = dir.walkTopDown().filter { it.extension == "kt" }.toList()

    @Test
    fun everyScannedDirectoryExistsAndHasKotlinSources() {
        for (dir in overGame) {
            assertTrue("${dir.path} is missing (a moved package would make the policy scan vacuous)", dir.isDirectory)
            assertTrue("${dir.path} has no .kt files", kotlinFiles(dir).isNotEmpty())
        }
    }

    @Test
    fun noBlurOrInfiniteAnimationInGameOverlays() {
        val banned = Regex("""\.blur\(|RenderEffect|rememberInfiniteTransition|infiniteRepeatable""")
        val offenders = overGame.flatMap { dir -> kotlinFiles(dir).filter { banned.containsMatchIn(it.readText()) } }
        assertEquals(emptyList<File>(), offenders)
    }
}
