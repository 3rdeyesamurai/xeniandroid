// GENERATED FILE - DO NOT EDIT.
// Source of truth: design/tokens/tokens.json (run design/tools/build-tokens.mjs).
// Tokens are unverified on a physical Galaxy Z Fold 7 (AGENTS.md honesty rule).

package com.xenia.fold7.ui.theme

import androidx.compose.material3.Typography
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp

/** Platform fonts only (no bundled font files). Sans = FontFamily.Default (One UI font on Samsung); mono for HUD numerals. */
object XeniaFontFamily {
    val sans: FontFamily = FontFamily.Default
    val mono: FontFamily = FontFamily.Monospace
}

/** Material 3 type scale. Sizes are sp: they scale with the user's font size (NFR-16). */
val XeniaTypography = Typography(
    displayLarge = TextStyle(fontFamily = XeniaFontFamily.sans, fontWeight = FontWeight.Normal, fontSize = 57.sp, lineHeight = 64.sp, letterSpacing = (-0.25).sp),
    displayMedium = TextStyle(fontFamily = XeniaFontFamily.sans, fontWeight = FontWeight.Normal, fontSize = 45.sp, lineHeight = 52.sp, letterSpacing = 0.sp),
    displaySmall = TextStyle(fontFamily = XeniaFontFamily.sans, fontWeight = FontWeight.Normal, fontSize = 36.sp, lineHeight = 44.sp, letterSpacing = 0.sp),
    headlineLarge = TextStyle(fontFamily = XeniaFontFamily.sans, fontWeight = FontWeight.Normal, fontSize = 32.sp, lineHeight = 40.sp, letterSpacing = 0.sp),
    headlineMedium = TextStyle(fontFamily = XeniaFontFamily.sans, fontWeight = FontWeight.Normal, fontSize = 28.sp, lineHeight = 36.sp, letterSpacing = 0.sp),
    headlineSmall = TextStyle(fontFamily = XeniaFontFamily.sans, fontWeight = FontWeight.Normal, fontSize = 24.sp, lineHeight = 32.sp, letterSpacing = 0.sp),
    titleLarge = TextStyle(fontFamily = XeniaFontFamily.sans, fontWeight = FontWeight.Normal, fontSize = 22.sp, lineHeight = 28.sp, letterSpacing = 0.sp),
    titleMedium = TextStyle(fontFamily = XeniaFontFamily.sans, fontWeight = FontWeight.Medium, fontSize = 16.sp, lineHeight = 24.sp, letterSpacing = 0.15.sp),
    titleSmall = TextStyle(fontFamily = XeniaFontFamily.sans, fontWeight = FontWeight.Medium, fontSize = 14.sp, lineHeight = 20.sp, letterSpacing = 0.1.sp),
    bodyLarge = TextStyle(fontFamily = XeniaFontFamily.sans, fontWeight = FontWeight.Normal, fontSize = 16.sp, lineHeight = 24.sp, letterSpacing = 0.5.sp),
    bodyMedium = TextStyle(fontFamily = XeniaFontFamily.sans, fontWeight = FontWeight.Normal, fontSize = 14.sp, lineHeight = 20.sp, letterSpacing = 0.25.sp),
    bodySmall = TextStyle(fontFamily = XeniaFontFamily.sans, fontWeight = FontWeight.Normal, fontSize = 12.sp, lineHeight = 16.sp, letterSpacing = 0.4.sp),
    labelLarge = TextStyle(fontFamily = XeniaFontFamily.sans, fontWeight = FontWeight.Medium, fontSize = 14.sp, lineHeight = 20.sp, letterSpacing = 0.1.sp),
    labelMedium = TextStyle(fontFamily = XeniaFontFamily.sans, fontWeight = FontWeight.Medium, fontSize = 12.sp, lineHeight = 16.sp, letterSpacing = 0.5.sp),
    labelSmall = TextStyle(fontFamily = XeniaFontFamily.sans, fontWeight = FontWeight.Medium, fontSize = 11.sp, lineHeight = 16.sp, letterSpacing = 0.5.sp),
)

/** Telemetry HUD text styles: tabular numerals so values do not jitter frame to frame. */
object XeniaHudTextStyles {
    val value = TextStyle(fontFamily = XeniaFontFamily.mono, fontWeight = FontWeight.SemiBold, fontSize = 20.sp, lineHeight = 24.sp, letterSpacing = 0.sp, fontFeatureSettings = "tnum")
    val valueCompact = TextStyle(fontFamily = XeniaFontFamily.mono, fontWeight = FontWeight.SemiBold, fontSize = 14.sp, lineHeight = 16.sp, letterSpacing = 0.sp, fontFeatureSettings = "tnum")
    val monoBody = TextStyle(fontFamily = XeniaFontFamily.mono, fontWeight = FontWeight.Normal, fontSize = 13.sp, lineHeight = 20.sp, letterSpacing = 0.sp, fontFeatureSettings = "tnum")
    val label = TextStyle(fontFamily = XeniaFontFamily.sans, fontWeight = FontWeight.SemiBold, fontSize = 12.sp, lineHeight = 14.sp, letterSpacing = 0.5.sp)
}
