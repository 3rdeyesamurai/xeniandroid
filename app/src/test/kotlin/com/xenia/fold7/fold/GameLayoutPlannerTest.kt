package com.xenia.fold7.fold

import com.xenia.fold7.nativebridge.FoldPosture
import com.xenia.fold7.ui.theme.XeniaLayout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class GameLayoutPlannerTest {
    /** Density 1: a 32 px safe band and 8 px clearance; matches the 40 px hinge below only where the hinge is taller. */
    private val m = HingeMetrics(minBandPx = 32, clearancePx = 8)
    private val hinge = HingeSnapshot(HingeState.HalfOpened, HingeOrientation.Horizontal, HingeBounds(0, 1000, 2000, 1040))

    @Test
    fun nonFlexPosturesAreFullScreen() {
        assertEquals(GameLayout.FullScreen, GameLayoutPlanner.plan(FoldPosture.Cover, true, null, 2000, m))
        assertEquals(GameLayout.FullScreen, GameLayoutPlanner.plan(FoldPosture.UnfoldedFlat, true, null, 2000, m))
    }

    @Test
    fun flexSplitsAtTheFoldLine() {
        val l = GameLayoutPlanner.plan(FoldPosture.HalfOpenedFlex, true, hinge, 2000, m) as GameLayout.FlexSplit
        assertEquals(Band(0, 1000), l.game)
        assertEquals(Band(1048, 2000), l.controls) // reported 40 px hinge is taller than the 32 px minimum, plus 8 px clearance
    }

    @Test
    fun flexWithoutHingeBoundsSplitsInTheMiddle() {
        val l = GameLayoutPlanner.plan(FoldPosture.HalfOpenedFlex, true, null, 1800, m) as GameLayout.FlexSplit
        assertEquals(Band(0, 884), l.game)
        assertEquals(Band(924, 1800), l.controls)
    }

    @Test
    fun disablingFlexSplitKeepsGameFullScreen() {
        assertEquals(GameLayout.FullScreen, GameLayoutPlanner.plan(FoldPosture.HalfOpenedFlex, false, hinge, 2000, m))
    }

    @Test
    fun hingeOutsideWindowIsClamped() {
        val odd = HingeSnapshot(HingeState.HalfOpened, HingeOrientation.Horizontal, HingeBounds(0, 1900, 2000, 2500))
        val l = GameLayoutPlanner.plan(FoldPosture.HalfOpenedFlex, true, odd, 2000, m) as GameLayout.FlexSplit
        assertEquals(Band(0, 1900), l.game)
        assertEquals(Band(2000, 2000), l.controls)
        assertEquals(0, l.controls.heightPx)
    }

    @Test
    fun zeroHeightWindowDoesNotSplit() = assertEquals(GameLayout.FullScreen, GameLayoutPlanner.plan(FoldPosture.HalfOpenedFlex, true, hinge, 0, m))

    // ---- Synthesised 32 dp safe band (ED lock 4, design/HANDOFF answer 4) ----

    @Test
    fun samsungZeroHeightHingeGetsA32dpBandAnd8dpClearance_density3() {
        val zero = HingeSnapshot(HingeState.HalfOpened, HingeOrientation.Horizontal, HingeBounds(0, 1000, 2000, 1000))
        val l = GameLayoutPlanner.plan(FoldPosture.HalfOpenedFlex, true, zero, 2000, HingeMetrics.forDensity(3f)) as GameLayout.FlexSplit
        assertEquals(Band(0, 952), l.game) // band 96 px centred on y = 1000
        assertEquals(Band(1072, 2000), l.controls) // 1048 + 24 px clearance
    }

    @Test
    fun aTallerReportedHingeWins_density3() {
        val tall = HingeSnapshot(HingeState.HalfOpened, HingeOrientation.Horizontal, HingeBounds(0, 900, 2000, 1100))
        val l = GameLayoutPlanner.plan(FoldPosture.HalfOpenedFlex, true, tall, 2000, HingeMetrics.forDensity(3f)) as GameLayout.FlexSplit
        assertEquals(Band(0, 900), l.game)
        assertEquals(Band(1124, 2000), l.controls) // 200 px band + 24 px clearance
    }

    @Test
    fun metricsAreThe32And8DpFromTheDesignSystem() {
        assertEquals(32f, XeniaLayout.hingeSafeBand.value, 0f)
        assertEquals(8f, XeniaLayout.hingeControlClearance.value, 0f)
        assertEquals(HingeMetrics(96, 24), HingeMetrics.forDensity(3f))
        assertEquals(HingeMetrics(84, 21), HingeMetrics.forDensity(2.625f))
    }

    @Test
    fun noContentCanEnterTheBandOrItsClearance() {
        for (density in listOf(1f, 2.625f, 3f)) {
            val metrics = HingeMetrics.forDensity(density)
            for (h in listOf(1800, 2000, 2184)) {
                for (hinge in listOf(null, HingeSnapshot(HingeState.HalfOpened, HingeOrientation.Horizontal, HingeBounds(0, h / 2, 2000, h / 2)))) {
                    val l = GameLayoutPlanner.plan(FoldPosture.HalfOpenedFlex, true, hinge, h, metrics) as GameLayout.FlexSplit
                    assertTrue(l.game.bottomPx <= h / 2 - metrics.minBandPx / 2)
                    assertTrue(l.controls.topPx >= h / 2 + metrics.minBandPx / 2 + metrics.clearancePx)
                    // the gap (safe band + clearance) is never smaller than the design minimum
                    assertTrue(l.controls.topPx - l.game.bottomPx >= metrics.minBandPx + metrics.clearancePx)
                }
            }
        }
    }

    @Test
    fun viewportIsTheLargestExact16x9IntegerRectangle() {
        assertEquals(ViewportRect(4, 372, 2176, 1224), GameLayoutPlanner.viewport(2184, 1968)) // inner display, flat
        assertEquals(ViewportRect(300, 0, 1920, 1080), GameLayoutPlanner.viewport(2520, 1080)) // cover
        assertEquals(ViewportRect(220, 1, 1744, 981), GameLayoutPlanner.viewport(2184, 984)) // tabletop top half
        assertEquals(ViewportRect(10, 0, 1280, 720), GameLayoutPlanner.viewport(1300, 720)) // generic: height-limited, centred
    }

    @Test
    fun viewportAlwaysFitsAndIsExactly16x9() {
        for ((w, h) in listOf(1080 to 2520, 2184 to 1968, 777 to 555, 16 to 9, 4000 to 100)) {
            val r = GameLayoutPlanner.viewport(w, h)
            assertTrue(r.left >= 0 && r.top >= 0 && r.left + r.width <= w && r.top + r.height <= h)
            assertEquals(r.width * 9, r.height * 16)
            assertEquals(0, r.width % 16)
        }
    }

    @Test
    fun noViewportWhenNothingFits() {
        assertEquals(ViewportRect.EMPTY, GameLayoutPlanner.viewport(15, 1000))
        assertEquals(ViewportRect.EMPTY, GameLayoutPlanner.viewport(0, 0))
    }

    @Test
    fun letterboxesWideContainer4x3() {
        val r = ViewportFit.fit(2000, 1000, 4, 3)
        assertEquals(ViewportRect(333, 0, 1333, 1000), r)
    }

    @Test
    fun pillarboxesTallContainer16x9() {
        val r = ViewportFit.fit(900, 2000, 16, 9)
        assertEquals(ViewportRect(0, 747, 900, 506), r)
    }

    @Test
    fun exactAspectFillsContainer() = assertEquals(ViewportRect(0, 0, 1600, 900), ViewportFit.fit(1600, 900, 16, 9))

    @Test
    fun neverStretchesNorOverflows() {
        for ((w, h) in listOf(1080 to 2520, 2184 to 1968, 2520 to 1080, 1 to 1, 7 to 3000)) {
            for ((aw, ah) in listOf(4 to 3, 16 to 9)) {
                val r = ViewportFit.fit(w, h, aw, ah)
                assertTrue(r.left >= 0 && r.top >= 0 && r.left + r.width <= w && r.top + r.height <= h)
                // aspect preserved within integer rounding (cross-multiplied error under one pixel of width)
                assertTrue(kotlin.math.abs(r.width.toLong() * ah - r.height.toLong() * aw) <= aw)
            }
        }
    }

    @Test
    fun emptyContainerYieldsEmptyRect() = assertEquals(ViewportRect(0, 0, 0, 0), ViewportFit.fit(0, 500, 16, 9))
}
