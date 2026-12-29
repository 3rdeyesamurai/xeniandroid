// Hand-maintained; generator (design/tokens) not in tree. Originally generated from design/tokens/tokens.json.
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
            background = 0xFF000000L,
            surface = 0xFF0B170EL,
            surfaceVariant = 0xFF16291BL,
            onBackground = 0xFFE8F5EAL,
            onSurface = 0xFFE8F5EAL,
            onSurfaceMuted = 0xFFB7C9BCL,
            primary = 0xFF39FF14L,
            onPrimary = 0xFF031400L,
            error = 0xFFFFAB91L,
            onError = 0xFF3A0E00L,
            outline = 0xFF6FA37AL,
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
