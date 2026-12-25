package com.xenia.fold7.ui.components

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBarItemColors
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.NavigationRailItemColors
import androidx.compose.material3.NavigationRailItemDefaults
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.drawOutline
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import com.xenia.fold7.ui.theme.GlassTone
import com.xenia.fold7.ui.theme.XeniaGlass
import com.xenia.fold7.ui.theme.XeniaShape

private val edgeWidth = 1.dp

private fun sheenBrush() = Brush.verticalGradient(0f to Color(XeniaGlass.SHEEN), XeniaGlass.SHEEN_END to Color.Transparent)

/**
 * Glass fill, top sheen and a thin neon edge behind the content. Brushes and the outline are cached until the size
 * changes, so there is no per-frame work; safe over the game surface.
 */
fun Modifier.glass(shape: Shape = XeniaShape.card, tone: GlassTone = GlassTone.Panel): Modifier = drawWithCache {
    val outline = shape.createOutline(size, layoutDirection, this)
    val fill = Brush.verticalGradient(listOf(Color(tone.top), Color(tone.bottom)))
    val sheen = sheenBrush()
    val edge = Brush.verticalGradient(listOf(Color(XeniaGlass.EDGE_TOP), Color(XeniaGlass.EDGE_BOTTOM)))
    val stroke = Stroke(width = edgeWidth.toPx())
    onDrawBehind {
        drawOutline(outline, fill)
        drawOutline(outline, sheen)
        drawOutline(outline, edge, style = stroke)
    }
}

/** Edge-to-edge glass for navigation bars: no rounding, one neon hairline on the side facing the content. */
fun Modifier.glassBar(vertical: Boolean = false): Modifier = drawWithCache {
    val fill = Brush.verticalGradient(listOf(Color(GlassTone.Overlay.top), Color(GlassTone.Overlay.bottom)))
    val sheen = sheenBrush()
    val w = edgeWidth.toPx()
    val lineStart: Offset
    val lineEnd: Offset
    if (vertical) {
        val x = if (layoutDirection == LayoutDirection.Ltr) size.width - w / 2f else w / 2f
        lineStart = Offset(x, 0f)
        lineEnd = Offset(x, size.height)
    } else {
        lineStart = Offset(0f, w / 2f)
        lineEnd = Offset(size.width, w / 2f)
    }
    onDrawBehind {
        drawRect(fill)
        drawRect(sheen)
        drawLine(XeniaGlass.accent.copy(alpha = 0.7f), lineStart, lineEnd, strokeWidth = w)
    }
}

/**
 * Static neon glow around a selected item: three fading strokes outside the bounds, each ring's corner radius grown by
 * its offset so the rings stay concentric with a card of [cornerRadius]. No-op when [active] is false.
 */
fun Modifier.neonGlow(active: Boolean, cornerRadius: Dp = 16.dp): Modifier = if (!active) this else drawWithCache {
    val stroke = Stroke(width = 2.dp.toPx())
    val radius = cornerRadius.toPx()
    val rings = (1..3).map { i -> 2.dp.toPx() * i to 0.3f / i }
    onDrawBehind {
        for ((grow, alpha) in rings) {
            drawRoundRect(
                color = XeniaGlass.accent.copy(alpha = alpha),
                topLeft = Offset(-grow, -grow),
                size = Size(size.width + grow * 2f, size.height + grow * 2f),
                cornerRadius = CornerRadius(radius + grow),
                style = stroke,
            )
        }
    }
}

/** True-black app backdrop with a faint neon bloom at the top-left, so translucent glass has something to show. */
fun Modifier.xeniaBackdrop(): Modifier = drawWithCache {
    val bloom = Brush.radialGradient(
        listOf(Color(XeniaGlass.BACKDROP_GLOW), Color.Transparent),
        center = Offset(size.width * 0.15f, 0f),
        radius = maxOf(size.width, size.height, 1f) * 0.8f,
    )
    onDrawBehind {
        drawRect(Color.Black)
        drawRect(bloom)
    }
}

/** Rounded glass container; content colour is onSurface. Blocks touches like any Surface (do not use over the HUD). */
@Composable
fun GlassPanel(
    modifier: Modifier = Modifier,
    shape: Shape = XeniaShape.card,
    tone: GlassTone = GlassTone.Panel,
    content: @Composable () -> Unit,
) {
    Surface(
        modifier = modifier.glass(shape, tone),
        shape = shape,
        color = Color.Transparent,
        contentColor = MaterialTheme.colorScheme.onSurface,
        content = content,
    )
}

@Composable
fun glassNavigationBarItemColors(): NavigationBarItemColors {
    val scheme = MaterialTheme.colorScheme
    return NavigationBarItemDefaults.colors(
        selectedIconColor = scheme.primary,
        selectedTextColor = scheme.primary,
        indicatorColor = XeniaGlass.selectedFill,
        unselectedIconColor = scheme.onSurfaceVariant,
        unselectedTextColor = scheme.onSurfaceVariant,
    )
}

@Composable
fun glassNavigationRailItemColors(): NavigationRailItemColors {
    val scheme = MaterialTheme.colorScheme
    return NavigationRailItemDefaults.colors(
        selectedIconColor = scheme.primary,
        selectedTextColor = scheme.primary,
        indicatorColor = XeniaGlass.selectedFill,
        unselectedIconColor = scheme.onSurfaceVariant,
        unselectedTextColor = scheme.onSurfaceVariant,
    )
}
