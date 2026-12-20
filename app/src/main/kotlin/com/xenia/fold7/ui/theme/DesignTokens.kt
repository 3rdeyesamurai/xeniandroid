package com.xenia.fold7.ui.theme

/**
 * Swappable design tokens. This file and [DefaultTokens] are the single integration point for the UI/UX Design
 * Engineer's generated tokens (design/tokens): replace the values in [DefaultTokens] (or generate that file) and
 * nothing else in :app needs to change. Colors are 0xAARRGGBB so contrast can be unit-tested without Compose.
 *
 * PLACEHOLDER VALUES - no project design system exists yet (no design branch was present when M0 was built).
 */
data class ColorTokens(
    val background: Long,
    val surface: Long,
    val surfaceVariant: Long,
    val onBackground: Long,
    val onSurface: Long,
    val onSurfaceMuted: Long,
    val primary: Long,
    val onPrimary: Long,
    val error: Long,
    val onError: Long,
    val outline: Long,
    val statusVerified: Long,
    val statusUnverified: Long,
    val statusMismatch: Long,
)

data class SpacingTokens(val xs: Int, val sm: Int, val md: Int, val lg: Int, val xl: Int)

data class RadiusTokens(val sm: Int, val md: Int, val lg: Int)

data class TypeTokens(val bodySp: Int, val labelSp: Int, val titleSp: Int, val headlineSp: Int, val monoSp: Int)

data class DesignTokens(
    val colors: ColorTokens,
    val spacing: SpacingTokens,
    val radius: RadiusTokens,
    val type: TypeTokens,
    /** Minimum interactive size in dp (WCAG 2.5.8 / Material 48 dp). */
    val minTouchTargetDp: Int,
)

object DefaultTokens {
    val dark = DesignTokens(
        colors = ColorTokens(
            background = 0xFF0E1116,
            surface = 0xFF161B22,
            surfaceVariant = 0xFF212A36,
            onBackground = 0xFFE6EAF0,
            onSurface = 0xFFE6EAF0,
            onSurfaceMuted = 0xFFAAB5C3,
            primary = 0xFF8AB4FF,
            onPrimary = 0xFF08162B,
            error = 0xFFFF8A80,
            onError = 0xFF2A0A08,
            outline = 0xFF7C8898,
            statusVerified = 0xFF7EE0A0,
            statusUnverified = 0xFFFFD27A,
            statusMismatch = 0xFFFF8A80,
        ),
        spacing = SpacingTokens(xs = 4, sm = 8, md = 16, lg = 24, xl = 32),
        radius = RadiusTokens(sm = 6, md = 12, lg = 20),
        type = TypeTokens(bodySp = 16, labelSp = 14, titleSp = 22, headlineSp = 28, monoSp = 14),
        minTouchTargetDp = 48,
    )
}
