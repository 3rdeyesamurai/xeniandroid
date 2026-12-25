package com.xenia.fold7.ui.theme

import androidx.compose.ui.graphics.Color

/**
 * Black + neon "glass" (Aero-style) surfaces: a translucent green-tinted fill, a static top sheen, a thin neon edge and a
 * neon glow for focus and selection. Values are 0xAARRGGBB so [Contrast] can test text on the composited glass without
 * Compose. Compose cannot blur what is behind a view (least of all a SurfaceView), so the glass is gradients only, and the
 * fills are opaque enough that text stays >= 4.5:1 over a white backdrop (live game video under the in-game overlay).
 */
object XeniaGlass {
    const val ACCENT = 0xFF39FF14L

    const val PANEL_TOP = 0xE6102A12L
    const val PANEL_BOTTOM = 0xEB040A05L
    const val OVERLAY_TOP = 0xF00E2410L
    const val OVERLAY_BOTTOM = 0xF5030703L

    /** White sheen at the top edge, fading out at [SHEEN_END] of the panel height. */
    const val SHEEN = 0x14FFFFFFL
    const val SHEEN_END = 0.45f

    const val EDGE_TOP = 0xE639FF14L
    const val EDGE_BOTTOM = 0x4D39FF14L
    const val SELECTED_FILL = 0x2E39FF14L
    const val GLOW = 0x6639FF14L

    /** Faint neon bloom drawn over the black app backdrop so the glass reads as glass. */
    const val BACKDROP_GLOW = 0x2239FF14L

    val accent = Color(ACCENT)
    val selectedFill = Color(SELECTED_FILL)
    val glow = Color(GLOW)
}

/** Glass fill strength. Overlay is for anything over live game video or a dimmed window (in-game panel, HUD, dialogs, bars). */
enum class GlassTone(val top: Long, val bottom: Long) {
    Panel(XeniaGlass.PANEL_TOP, XeniaGlass.PANEL_BOTTOM),
    Overlay(XeniaGlass.OVERLAY_TOP, XeniaGlass.OVERLAY_BOTTOM),
}
