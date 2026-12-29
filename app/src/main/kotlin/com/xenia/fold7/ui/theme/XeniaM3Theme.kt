// Hand-maintained; generator (design/tokens) not in tree. Originally generated from design/tokens/tokens.json.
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
 * 3dp neon ring drawn 2dp OUTSIDE the control bounds so it is visible on every fill (>= 3:1 on all surface tiers), with a
 * wider translucent stroke behind it as the glow. Static: nothing animates while focused.
 * Apply to every focusable that is not already a Material component with a visible focus indication.
 *
 * @param inset draw the ring and glow inside the bounds instead, for controls whose parent clips them (navigation bar items).
 */
fun Modifier.xeniaFocusRing(cornerRadius: Dp = XeniaSpacing.md, inset: Boolean = false): Modifier = composed {
    var focused by remember { mutableStateOf(false) }
    this.onFocusChanged { focused = it.isFocused || it.hasFocus }.drawWithContent {
        drawContent()
        if (focused) {
            val w = XeniaSize.focusRingWidth.toPx()
            // Signed distance of each stroke's centre line outside the bounds (negative = inside).
            val ringOff = if (inset) -w / 2f else XeniaSize.focusRingOffset.toPx() + w / 2f
            val glowOff = if (inset) -w * 1.5f else ringOff
            fun ring(color: androidx.compose.ui.graphics.Color, off: Float, width: Float) = drawRoundRect(
                color = color,
                topLeft = Offset(-off, -off),
                size = Size(size.width + off * 2f, size.height + off * 2f),
                cornerRadius = CornerRadius(maxOf(0f, cornerRadius.toPx() + off)),
                style = Stroke(width = width),
            )
            ring(XeniaGlass.glow, glowOff, w * 3f)
            ring(XeniaFocus.ring, ringOff, w)
        }
    }
}
