// GENERATED FILE - DO NOT EDIT.
// Source of truth: design/tokens/tokens.json (run design/tools/build-tokens.mjs).
// Tokens are unverified on a physical Galaxy Z Fold 7 (AGENTS.md honesty rule).

package com.xenia.fold7.ui.theme

import androidx.compose.foundation.layout.sizeIn
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.Dp

/** Full Material 3 dark theme from tokens (colour scheme, type scale, shapes). Named XeniaM3Theme so it never collides with the app shell XeniaTheme(tokens, content). */
@Composable
fun XeniaM3Theme(content: @Composable () -> Unit) {
    MaterialTheme(colorScheme = XeniaDarkColorScheme, typography = XeniaTypography, shapes = XeniaShapes, content = content)
}

/** Material's own minimumInteractiveComponentSize() is 48dp; use this where a custom control is not a Material component. */
fun Modifier.xeniaMinTouchTarget(): Modifier = sizeIn(minWidth = XeniaSize.touchMin, minHeight = XeniaSize.touchMin)

/**
 * DPAD / gamepad / keyboard focus ring (design/components/components.md section 'Focus').
 * 3dp white ring drawn 2dp OUTSIDE the control bounds so it is visible on every fill (>= 3:1 on all surface tiers).
 * Apply to every focusable that is not already a Material component with a visible focus indication.
 */
fun Modifier.xeniaFocusRing(cornerRadius: Dp = XeniaSpacing.md): Modifier = composed {
    var focused by remember { mutableStateOf(false) }
    this.onFocusChanged { focused = it.isFocused || it.hasFocus }.drawWithContent {
        drawContent()
        if (focused) {
            val off = XeniaSize.focusRingOffset.toPx() + XeniaSize.focusRingWidth.toPx() / 2f
            drawRoundRect(
                color = XeniaFocus.ring,
                topLeft = Offset(-off, -off),
                size = Size(size.width + off * 2f, size.height + off * 2f),
                cornerRadius = CornerRadius(cornerRadius.toPx() + off),
                style = Stroke(width = XeniaSize.focusRingWidth.toPx()),
            )
        }
    }
}
