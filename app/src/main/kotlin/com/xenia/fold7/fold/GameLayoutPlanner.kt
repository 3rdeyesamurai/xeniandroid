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

    /** Tabletop: game and HUD in the upper [game] band, controls in the lower [controls] band; the gap between is the safe band. */
    data class FlexSplit(val game: Band, val controls: Band) : GameLayout
}

/** Hinge-safety sizes in pixels for the current display density (design/HANDOFF answer 4). */
data class HingeMetrics(val minBandPx: Int, val clearancePx: Int) {
    companion object {
        /** Samsung reports occlusion NONE with a zero-height bounds line, so a 32 dp band is synthesised around the fold. */
        const val SAFE_BAND_DP = 32f
        /** No control may sit closer than 8 dp to the safe band. */
        const val CONTROL_CLEARANCE_DP = 8f

        fun forDensity(density: Float) = HingeMetrics(
            minBandPx = kotlin.math.round(SAFE_BAND_DP * density).toInt(),
            clearancePx = kotlin.math.round(CONTROL_CLEARANCE_DP * density).toInt(),
        )
    }
}

object GameLayoutPlanner {
    /**
     * The game viewport: the largest exact 16:9 integer rectangle (16k x 9k) that fits the available area, centred.
     * An exact multiple keeps the integer scale factor to the guest's 1280x720 frame (2184x1968 gives 2176x1224,
     * 2520x1080 gives 1920x1080, 2184x984 gives 1744x981). Empty when not even 16x9 fits.
     */
    fun viewport(areaWidthPx: Int, areaHeightPx: Int): ViewportRect {
        if (areaWidthPx <= 0 || areaHeightPx <= 0) return ViewportRect.EMPTY
        val k = minOf(areaWidthPx / 16, areaHeightPx / 9)
        if (k <= 0) return ViewportRect.EMPTY
        val w = 16 * k
        val h = 9 * k
        return ViewportRect((areaWidthPx - w) / 2, (areaHeightPx - h) / 2, w, h)
    }

    /**
     * @param flexSplitEnabled user toggle (AC-FOLD-2.2); when off the game stays full-screen even half-opened.
     * @param hinge folding feature in window pixels, used to centre the safe band on the fold line.
     * @param windowHeightPx full window height; fallback fold centre is the middle of the window.
     * @param metrics safe-band height and control clearance in pixels. The band is centred on the fold and is at least
     *   [HingeMetrics.minBandPx] tall; a taller reported hinge wins. The game band ends where the safe band starts, the
     *   controls band starts [HingeMetrics.clearancePx] below it, so nothing focusable can sit in or next to the fold.
     */
    fun plan(
        posture: FoldPosture,
        flexSplitEnabled: Boolean,
        hinge: HingeSnapshot?,
        windowHeightPx: Int,
        metrics: HingeMetrics,
    ): GameLayout {
        if (posture != FoldPosture.HalfOpenedFlex || !flexSplitEnabled || windowHeightPx <= 0) return GameLayout.FullScreen
        val b = hinge?.bounds
        val centre = if (b != null) (b.top + b.bottom) / 2 else windowHeightPx / 2
        val half = maxOf(((b?.bottom ?: 0) - (b?.top ?: 0)) / 2, metrics.minBandPx / 2)
        val bandTop = (centre - half).coerceIn(0, windowHeightPx)
        val bandBottom = (centre + half).coerceIn(bandTop, windowHeightPx)
        return GameLayout.FlexSplit(
            game = Band(0, bandTop),
            controls = Band((bandBottom + metrics.clearancePx).coerceAtMost(windowHeightPx), windowHeightPx),
        )
    }
}

/** Centered rectangle inside a container, in pixels. */
data class ViewportRect(val left: Int, val top: Int, val width: Int, val height: Int) {
    companion object {
        val EMPTY = ViewportRect(0, 0, 0, 0)
    }
}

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
