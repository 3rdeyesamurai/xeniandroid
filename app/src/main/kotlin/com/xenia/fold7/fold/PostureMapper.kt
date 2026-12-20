package com.xenia.fold7.fold

import com.xenia.fold7.nativebridge.FoldPosture

enum class HingeState { Flat, HalfOpened }

enum class HingeOrientation { Horizontal, Vertical }

/** Pixel rectangle of the fold/hinge in window coordinates. */
data class HingeBounds(val left: Int, val top: Int, val right: Int, val bottom: Int)

/** Platform-independent copy of a Jetpack WindowManager `FoldingFeature`. */
data class HingeSnapshot(
    val state: HingeState,
    val orientation: HingeOrientation,
    val bounds: HingeBounds,
)

/**
 * Platform-independent view of the display: **maximum window size** in dp (the whole display the app is on, not the
 * possibly split-screen window) plus the folding feature, if any. Classifying from the display keeps an inner-screen
 * split-screen window (e.g. 428 dp wide) from being mistaken for the cover display (design/HANDOFF answer 3).
 */
data class WindowSnapshot(
    val widthDp: Float,
    val heightDp: Float,
    val hinge: HingeSnapshot?,
) {
    companion object {
        /** Builds a snapshot from WindowMetricsCalculator.computeMaximumWindowMetrics bounds (pixels) and the density. */
        fun ofDisplay(maxWidthPx: Int, maxHeightPx: Int, density: Float, hinge: HingeSnapshot?) =
            WindowSnapshot(maxWidthPx / density, maxHeightPx / density, hinge)
    }
}

/**
 * Maps a [WindowSnapshot] to the three postures of FR-FOLD-1 / contracts `FoldPosture`.
 *
 * - Half-opened hinge with a horizontal fold line -> [FoldPosture.HalfOpenedFlex] (tabletop).
 * - Any other folding feature (flat, or half-opened with a vertical "book" fold) -> [FoldPosture.UnfoldedFlat].
 * - No folding feature: the inner display reports none when fully flat, so the display size decides. A window whose
 *   smallest side is below [COVER_MAX_SMALLEST_SIDE_DP] is the cover display (works in both orientations).
 *
 * The 600 dp threshold is a heuristic (Material compact/medium boundary) and is **unverified on device**.
 */
object PostureMapper {
    const val COVER_MAX_SMALLEST_SIDE_DP = 600f

    fun map(window: WindowSnapshot): FoldPosture {
        val hinge = window.hinge
        if (hinge != null) {
            return if (hinge.state == HingeState.HalfOpened && hinge.orientation == HingeOrientation.Horizontal) {
                FoldPosture.HalfOpenedFlex
            } else {
                FoldPosture.UnfoldedFlat
            }
        }
        return if (minOf(window.widthDp, window.heightDp) < COVER_MAX_SMALLEST_SIDE_DP) {
            FoldPosture.Cover
        } else {
            FoldPosture.UnfoldedFlat
        }
    }
}
