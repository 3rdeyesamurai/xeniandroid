// GENERATED FILE - DO NOT EDIT.
// Source of truth: design/tokens/tokens.json (run design/tools/build-tokens.mjs).
// Tokens are unverified on a physical Galaxy Z Fold 7 (AGENTS.md honesty rule).

package com.xenia.fold7.ui.theme

/**
 * Drop-in values for the app shell DesignTokens data classes (ui/theme/DesignTokens.kt).
 * Install: delete the 'object DefaultTokens { ... }' block from DesignTokens.kt and add this file as ui/theme/DefaultTokens.kt.
 * Dark only: the PRD defines no light scheme (design/HANDOFF.md, decision D-1). Status colours are the CVD-safe palette:
 * verified = BLUE (not green); meaning is always carried by label + glyph as well (design/HANDOFF.md section 5).
 */
object DefaultTokens {
    val dark = DesignTokens(
        colors = ColorTokens(
            background = 0xFF07090CL,
            surface = 0xFF141820L,
            surfaceVariant = 0xFF242A35L,
            onBackground = 0xFFE9EDF3L,
            onSurface = 0xFFE9EDF3L,
            onSurfaceMuted = 0xFFAAB4C3L,
            primary = 0xFF8BE15CL,
            onPrimary = 0xFF0A1400L,
            error = 0xFFFF9A78L,
            onError = 0xFF3A0E00L,
            outline = 0xFF8590A2L,
            statusVerified = 0xFF6EC3FFL,
            statusUnverified = 0xFFFFF50FL,
            statusMismatch = 0xFFFF5A91L,
        ),
        // The shell scale xs/sm/md/lg/xl maps to space.xs/sm/lg/xxl/x3l.
        spacing = SpacingTokens(xs = 4, sm = 8, md = 16, lg = 24, xl = 32),
        // shape.sm / shape.card / shape.xl
        radius = RadiusTokens(sm = 8, md = 16, lg = 28),
        // bodyLarge / labelLarge / titleLarge / headlineMedium / monoBody
        type = TypeTokens(bodySp = 16, labelSp = 14, titleSp = 22, headlineSp = 28, monoSp = 13),
        minTouchTargetDp = 48,
    )
}
