// GENERATED FILE - DO NOT EDIT.
// Source of truth: design/tokens/tokens.json (run design/tools/build-tokens.mjs).
// Tokens are unverified on a physical Galaxy Z Fold 7 (AGENTS.md honesty rule).

package com.xenia.fold7.ui.theme

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

object XeniaSpacing {
    val none: Dp = 0.dp
    val xxs: Dp = 2.dp
    val xs: Dp = 4.dp
    val sm: Dp = 8.dp
    val md: Dp = 12.dp
    val lg: Dp = 16.dp
    val xl: Dp = 20.dp
    val xxl: Dp = 24.dp
    val x3l: Dp = 32.dp
    val x4l: Dp = 40.dp
    val x5l: Dp = 48.dp
    val x6l: Dp = 64.dp
}

object XeniaSize {
    val touchMin: Dp = 48.dp
    val touchGamepad: Dp = 56.dp
    val iconSm: Dp = 20.dp
    val icon: Dp = 24.dp
    val iconLg: Dp = 32.dp
    val focusRingWidth: Dp = 3.dp
    val focusRingInner: Dp = 2.dp
    val focusRingOffset: Dp = 2.dp
    val navBarHeight: Dp = 80.dp
    val navRailWidth: Dp = 96.dp
    val topBarHeight: Dp = 64.dp
    val switchTrackW: Dp = 52.dp
    val switchTrackH: Dp = 32.dp
    val badgeHeight: Dp = 28.dp
    val hudPillHeight: Dp = 32.dp
    val cardMinWidth: Dp = 168.dp
    val contentMaxWidth: Dp = 1040.dp
}

/** Window size classes + Galaxy Z Fold 7 posture viewports (dp). Spec-derived approximations - UNVERIFIED on device. */
object XeniaLayout {
    val compactMax: Dp = 599.dp
    val mediumMin: Dp = 600.dp
    val expandedMin: Dp = 840.dp
    val marginCompact: Dp = 16.dp
    val marginMedium: Dp = 24.dp
    val marginExpanded: Dp = 24.dp
    val gutterCompact: Dp = 12.dp
    val gutterMedium: Dp = 16.dp
    val gutterExpanded: Dp = 24.dp
    val coverWidth: Dp = 412.dp
    val coverHeight: Dp = 962.dp
    val flatWidth: Dp = 856.dp
    val flatHeight: Dp = 950.dp
    val flexWidth: Dp = 950.dp
    val flexHeight: Dp = 856.dp
    val hingeSafeBand: Dp = 32.dp
    val hingeControlClearance: Dp = 8.dp
}

object XeniaMotion {
    const val short2Ms: Int = 100
    const val short4Ms: Int = 200
    const val medium2Ms: Int = 300
    const val medium4Ms: Int = 400
    val standard = CubicBezierEasing(0.2f, 0f, 0f, 1f)
    val emphasizedDecelerate = CubicBezierEasing(0.05f, 0.7f, 0.1f, 1f)
    val emphasizedAccelerate = CubicBezierEasing(0.3f, 0f, 0.8f, 0.15f)
}
