package com.xenia.fold7.fold

import com.xenia.fold7.nativebridge.FoldPosture
import org.junit.Assert.assertEquals
import org.junit.Test

class PostureMapperTest {
    private val hingeBounds = HingeBounds(0, 900, 1968, 920)

    private fun win(w: Float, h: Float, hinge: HingeSnapshot? = null) = WindowSnapshot(w, h, hinge)

    private fun hinge(state: HingeState, orientation: HingeOrientation) = HingeSnapshot(state, orientation, hingeBounds)

    @Test
    fun coverDisplayPortraitAndLandscape() {
        assertEquals(FoldPosture.Cover, PostureMapper.map(win(360f, 800f)))
        assertEquals(FoldPosture.Cover, PostureMapper.map(win(800f, 360f)))
    }

    @Test
    fun unfoldedInnerDisplayWithoutHingeFeatureIsFlat() {
        assertEquals(FoldPosture.UnfoldedFlat, PostureMapper.map(win(840f, 750f)))
        assertEquals(FoldPosture.UnfoldedFlat, PostureMapper.map(win(750f, 840f)))
    }

    @Test
    fun coverThresholdIsExclusive() {
        assertEquals(FoldPosture.Cover, PostureMapper.map(win(599.9f, 900f)))
        assertEquals(FoldPosture.UnfoldedFlat, PostureMapper.map(win(600f, 900f)))
    }

    @Test
    fun flatFoldingFeatureIsUnfoldedFlat() {
        assertEquals(FoldPosture.UnfoldedFlat, PostureMapper.map(win(840f, 750f, hinge(HingeState.Flat, HingeOrientation.Horizontal))))
        assertEquals(FoldPosture.UnfoldedFlat, PostureMapper.map(win(840f, 750f, hinge(HingeState.Flat, HingeOrientation.Vertical))))
    }

    @Test
    fun halfOpenedHorizontalIsFlexTabletop() {
        assertEquals(FoldPosture.HalfOpenedFlex, PostureMapper.map(win(840f, 750f, hinge(HingeState.HalfOpened, HingeOrientation.Horizontal))))
    }

    @Test
    fun halfOpenedVerticalBookPostureIsNotFlex() {
        assertEquals(FoldPosture.UnfoldedFlat, PostureMapper.map(win(840f, 750f, hinge(HingeState.HalfOpened, HingeOrientation.Vertical))))
    }

    @Test
    fun hingeWinsOverWindowSizeHeuristic() {
        // A small split-screen window can still report the hinge; the explicit signal beats the size guess.
        assertEquals(FoldPosture.HalfOpenedFlex, PostureMapper.map(win(400f, 300f, hinge(HingeState.HalfOpened, HingeOrientation.Horizontal))))
    }

    @Test
    fun postureCodesMatchTheFfiContract() {
        assertEquals(listOf(0, 1, 2), FoldPosture.entries.map { it.code })
    }
}
