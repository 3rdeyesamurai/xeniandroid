package com.xenia.fold7.ui.theme

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily

val LocalDesignTokens = staticCompositionLocalOf { DefaultTokens.dark }

val MonoStyle = TextStyle(fontFamily = FontFamily.Monospace)

/** Dark-only: never follows the system theme or dynamic colour (ED lock 1). */
@Composable
fun XeniaTheme(tokens: DesignTokens = DefaultTokens.dark, content: @Composable () -> Unit) {
    CompositionLocalProvider(LocalDesignTokens provides tokens) {
        XeniaM3Theme(content)
    }
}
