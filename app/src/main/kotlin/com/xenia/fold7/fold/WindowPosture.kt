package com.xenia.fold7.fold

import android.app.Activity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.window.layout.FoldingFeature
import androidx.window.layout.WindowInfoTracker
import androidx.window.layout.WindowLayoutInfo
import androidx.window.layout.WindowMetricsCalculator

/** Converts Jetpack WindowManager's `FoldingFeature` into the platform-independent [HingeSnapshot]. */
fun FoldingFeature.toHingeSnapshot(): HingeSnapshot = HingeSnapshot(
    state = if (state == FoldingFeature.State.HALF_OPENED) HingeState.HalfOpened else HingeState.Flat,
    orientation = if (orientation == FoldingFeature.Orientation.HORIZONTAL) HingeOrientation.Horizontal else HingeOrientation.Vertical,
    bounds = HingeBounds(bounds.left, bounds.top, bounds.right, bounds.bottom),
)

/** Collects WindowManager layout info + window size and forwards a [WindowSnapshot] to [PostureViewModel]. */
@Composable
fun PostureEffect(activity: Activity, posture: PostureViewModel) {
    val layoutInfo by produceState<WindowLayoutInfo?>(null, activity) {
        WindowInfoTracker.getOrCreate(activity).windowLayoutInfo(activity).collect { value = it }
    }
    val config = LocalConfiguration.current
    val density = LocalDensity.current.density
    LaunchedEffect(layoutInfo, config, density) {
        val calculator = WindowMetricsCalculator.getOrCreate()
        val bounds = calculator.computeCurrentWindowMetrics(activity).bounds // the window: swapchain size and Flex split
        val display = calculator.computeMaximumWindowMetrics(activity).bounds // the display: classifies Cover vs Flat
        val hinge = layoutInfo?.displayFeatures.orEmpty().filterIsInstance<FoldingFeature>().firstOrNull()?.toHingeSnapshot()
        posture.onWindowChanged(
            WindowSnapshot.ofDisplay(display.width(), display.height(), density, hinge),
            widthPx = bounds.width(),
            heightPx = bounds.height(),
            density = density,
        )
    }
}
