package com.xenia.fold7.fold

import com.xenia.fold7.nativebridge.FoldPosture
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class GameLayoutPlannerTest {
    private val hinge = HingeSnapshot(HingeState.HalfOpened, HingeOrientation.Horizontal, HingeBounds(0, 1000, 2000, 1040))

    @Test
    fun nonFlexPosturesAreFullScreen() {
        assertEquals(GameLayout.FullScreen, GameLayoutPlanner.plan(FoldPosture.Cover, true, null, 2000))
        assertEquals(GameLayout.FullScreen, GameLayoutPlanner.plan(FoldPosture.UnfoldedFlat, true, null, 2000))
    }

    @Test
    fun flexSplitsAtTheFoldLine() {
        val l = GameLayoutPlanner.plan(FoldPosture.HalfOpenedFlex, true, hinge, 2000) as GameLayout.FlexSplit
        assertEquals(Band(0, 1000), l.game)
        assertEquals(Band(1040, 2000), l.controls)
    }

    @Test
    fun flexWithoutHingeBoundsSplitsInTheMiddle() {
        val l = GameLayoutPlanner.plan(FoldPosture.HalfOpenedFlex, true, null, 1800) as GameLayout.FlexSplit
        assertEquals(Band(0, 900), l.game)
        assertEquals(Band(900, 1800), l.controls)
    }

    @Test
    fun disablingFlexSplitKeepsGameFullScreen() {
        assertEquals(GameLayout.FullScreen, GameLayoutPlanner.plan(FoldPosture.HalfOpenedFlex, false, hinge, 2000))
    }

    @Test
    fun hingeOutsideWindowIsClamped() {
        val odd = HingeSnapshot(HingeState.HalfOpened, HingeOrientation.Horizontal, HingeBounds(0, 1900, 2000, 2500))
        val l = GameLayoutPlanner.plan(FoldPosture.HalfOpenedFlex, true, odd, 2000) as GameLayout.FlexSplit
        assertEquals(Band(0, 1900), l.game)
        assertEquals(Band(2000, 2000), l.controls)
        assertEquals(0, l.controls.heightPx)
    }

    @Test
    fun zeroHeightWindowDoesNotSplit() = assertEquals(GameLayout.FullScreen, GameLayoutPlanner.plan(FoldPosture.HalfOpenedFlex, true, hinge, 0))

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
