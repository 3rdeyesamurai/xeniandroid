package com.xenia.fold7.ui

import com.xenia.fold7.fold.PostureMapper
import com.xenia.fold7.fold.WindowSnapshot
import com.xenia.fold7.nativebridge.FoldPosture
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ShellLayoutTest {
    private fun layout(w: Float) = ShellLayout.from(w, 900f)

    @Test
    fun boundariesAre600And840() {
        assertEquals(WidthClass.Compact, layout(0f).widthClass)
        assertEquals(WidthClass.Compact, layout(599.9f).widthClass)
        assertEquals(WidthClass.Medium, layout(600f).widthClass)
        assertEquals(WidthClass.Medium, layout(839.9f).widthClass)
        assertEquals(WidthClass.Expanded, layout(840f).widthClass)
        assertEquals(WidthClass.Expanded, layout(2000f).widthClass)
    }

    @Test
    fun compactIsBottomBarOneColumn() {
        val l = layout(412f) // Cover
        assertEquals(NavigationStyle.BottomBar, l.navigation)
        assertFalse(l.twoPane)
    }

    @Test
    fun mediumDegradesTwoPaneToOnePanePlusRail() {
        val l = layout(820f) // Flat inner display with a larger Display size / font scale
        assertEquals(NavigationStyle.Rail, l.navigation)
        assertFalse(l.twoPane)
    }

    @Test
    fun expandedIsRailPlusTwoPanes() {
        val l = layout(856f) // Flat inner display
        assertEquals(NavigationStyle.Rail, l.navigation)
        assertTrue(l.twoPane)
    }

    @Test
    fun innerScreenSplitScreenWindowIsNotCover_postureUsesDisplayMetricsLayoutUsesWindow() {
        // Inner display 856 x 950 dp at density 2 (maximum window metrics), app in a 428 dp wide split-screen window.
        val posture = PostureMapper.map(WindowSnapshot.ofDisplay(maxWidthPx = 1712, maxHeightPx = 1900, density = 2f, hinge = null))
        assertEquals(FoldPosture.UnfoldedFlat, posture)
        // The window itself is Compact, so the layout is one column + bottom bar, but the posture is not Cover.
        assertEquals(WidthClass.Compact, ShellLayout.from(428f, 950f).widthClass)
        // Misreading the window as the display would have said Cover:
        assertEquals(FoldPosture.Cover, PostureMapper.map(WindowSnapshot(428f, 950f, null)))
    }

    @Test
    fun coverDisplayIsCoverEvenInSplitScreen() {
        // Cover display 412 x 962 dp at density 2.625 (1081 x 2525 px).
        val posture = PostureMapper.map(WindowSnapshot.ofDisplay(1081, 2525, 2.625f, null))
        assertEquals(FoldPosture.Cover, posture)
    }
}
