package com.xenia.fold7.fold

import com.xenia.fold7.nativebridge.FoldPosture

/** Vertical band of the window in pixels. */
data class Band(val topPx: Int, val bottomPx: Int) {
    val heightPx: Int get() = bottomPx - topPx
}

/** Where the game viewport and the controls/HUD live for a posture (FR-FOLD-4/5). */
sealed interface GameLayout {
    /** Game takes the whole window (letterboxed by [ViewportFit]); HUD/controls overlay it. */
    data object FullScreen : GameLayout

    /** Tabletop: game in the upper [game] band, on-screen controls and HUD in the lower [controls] band. */
    data class FlexSplit(val game: Band, val controls: Band) : GameLayout
}

object GameLayoutPlanner {
    /**
     * @param flexSplitEnabled user toggle (AC-FOLD-2.2); when off the game stays full-screen even half-opened.
     * @param hinge folding feature in window pixels, used to split exactly at the fold line.
     * @param windowHeightPx full window height; fallback split is the middle of the window.
     */
    fun plan(posture: FoldPosture, flexSplitEnabled: Boolean, hinge: HingeSnapshot?, windowHeightPx: Int): GameLayout {
        if (posture != FoldPosture.HalfOpenedFlex || !flexSplitEnabled || windowHeightPx <= 0) return GameLayout.FullScreen
        val splitTop = hinge?.bounds?.top?.coerceIn(0, windowHeightPx) ?: (windowHeightPx / 2)
        val splitBottom = hinge?.bounds?.bottom?.coerceIn(splitTop, windowHeightPx) ?: splitTop
        return GameLayout.FlexSplit(game = Band(0, splitTop), controls = Band(splitBottom, windowHeightPx))
    }
}

/** Centered rectangle inside a container, in pixels. */
data class ViewportRect(val left: Int, val top: Int, val width: Int, val height: Int)

/** Letterboxes (never stretches) a game of aspect [aspectW]:[aspectH] into a container (FR-FOLD-4). */
object ViewportFit {
    val ASPECT_4_3 = 4 to 3
    val ASPECT_16_9 = 16 to 9

    fun fit(containerW: Int, containerH: Int, aspectW: Int, aspectH: Int): ViewportRect {
        require(aspectW > 0 && aspectH > 0) { "aspect must be positive" }
        if (containerW <= 0 || containerH <= 0) return ViewportRect(0, 0, 0, 0)
        // Compare containerW/containerH with aspectW/aspectH without floating point.
        val widthLimited = containerW.toLong() * aspectH <= containerH.toLong() * aspectW
        val (w, h) = if (widthLimited) {
            containerW to (containerW.toLong() * aspectH / aspectW).toInt()
        } else {
            (containerH.toLong() * aspectW / aspectH).toInt() to containerH
        }
        return ViewportRect((containerW - w) / 2, (containerH - h) / 2, w, h)
    }
}
