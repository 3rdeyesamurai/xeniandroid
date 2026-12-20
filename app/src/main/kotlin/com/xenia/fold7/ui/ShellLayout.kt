package com.xenia.fold7.ui

import androidx.window.core.layout.WindowSizeClass
import androidx.window.core.layout.computeWindowSizeClass

/** Material window width classes (Compact < 600 dp, Medium 600-839 dp, Expanded >= 840 dp) of the *current window*. */
enum class WidthClass { Compact, Medium, Expanded }

enum class NavigationStyle { BottomBar, Rail }

/**
 * Layout decisions that follow the current window's WindowSizeClass, not the fold posture (design/HANDOFF answer 3).
 * Posture (Cover / Flat / Flex) decides hinge logic and which display is in use; this decides columns and navigation.
 * The Flat inner display (about 856 dp) is only ~16 dp above the Expanded boundary, so a larger display size or font
 * scale can drop it to Medium: [twoPane] is then false and screens must lay out as one pane next to the rail.
 */
data class ShellLayout(val widthClass: WidthClass) {
    /** Compact: bottom bar. Medium and Expanded: rail. (Flex split moves the bar into the lower band separately.) */
    val navigation: NavigationStyle get() = if (widthClass == WidthClass.Compact) NavigationStyle.BottomBar else NavigationStyle.Rail

    /** Only Expanded has room for two panes; Medium degrades to one pane plus the rail. */
    val twoPane: Boolean get() = widthClass == WidthClass.Expanded

    companion object {
        fun from(widthDp: Float, heightDp: Float): ShellLayout {
            val size = WindowSizeClass.BREAKPOINTS_V1.computeWindowSizeClass(widthDp, heightDp)
            val width = when {
                size.isWidthAtLeastBreakpoint(WindowSizeClass.WIDTH_DP_EXPANDED_LOWER_BOUND) -> WidthClass.Expanded
                size.isWidthAtLeastBreakpoint(WindowSizeClass.WIDTH_DP_MEDIUM_LOWER_BOUND) -> WidthClass.Medium
                else -> WidthClass.Compact
            }
            return ShellLayout(width)
        }
    }
}
