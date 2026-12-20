package com.xenia.fold7.ui.theme

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.sp

val LocalDesignTokens = staticCompositionLocalOf { DefaultTokens.dark }

private fun Long.c() = Color(this)

fun DesignTokens.toColorScheme() = darkColorScheme(
    primary = colors.primary.c(),
    onPrimary = colors.onPrimary.c(),
    background = colors.background.c(),
    onBackground = colors.onBackground.c(),
    surface = colors.surface.c(),
    onSurface = colors.onSurface.c(),
    surfaceVariant = colors.surfaceVariant.c(),
    onSurfaceVariant = colors.onSurfaceMuted.c(),
    error = colors.error.c(),
    onError = colors.onError.c(),
    outline = colors.outline.c(),
)

fun DesignTokens.toTypography() = Typography(
    bodyLarge = TextStyle(fontSize = type.bodySp.sp, lineHeight = (type.bodySp * 1.5f).sp),
    bodyMedium = TextStyle(fontSize = type.labelSp.sp, lineHeight = (type.labelSp * 1.5f).sp),
    labelLarge = TextStyle(fontSize = type.labelSp.sp, lineHeight = (type.labelSp * 1.4f).sp),
    titleLarge = TextStyle(fontSize = type.titleSp.sp, lineHeight = (type.titleSp * 1.3f).sp),
    titleMedium = TextStyle(fontSize = type.bodySp.sp, lineHeight = (type.bodySp * 1.4f).sp),
    headlineMedium = TextStyle(fontSize = type.headlineSp.sp, lineHeight = (type.headlineSp * 1.25f).sp),
)

val MonoStyle = TextStyle(fontFamily = FontFamily.Monospace)

@Composable
fun XeniaTheme(tokens: DesignTokens = DefaultTokens.dark, content: @Composable () -> Unit) {
    CompositionLocalProvider(LocalDesignTokens provides tokens) {
        MaterialTheme(colorScheme = tokens.toColorScheme(), typography = tokens.toTypography(), content = content)
    }
}
