package com.xenia.fold7.ui.theme

/**
 * Design token data classes. The values live in the generated [DefaultTokens] (design/tokens, branch
 * design/m0-fold7-ui; do not edit it by hand - regenerate with design/tools/build-tokens.mjs). Colors are 0xAARRGGBB
 * so contrast can be unit-tested without Compose. The shell is dark-only (PRD has no light scheme, decision D-1).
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
