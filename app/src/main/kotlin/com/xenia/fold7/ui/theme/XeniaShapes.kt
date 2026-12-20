// GENERATED FILE - DO NOT EDIT.
// Source of truth: design/tokens/tokens.json (run design/tools/build-tokens.mjs).
// Tokens are unverified on a physical Galaxy Z Fold 7 (AGENTS.md honesty rule).

package com.xenia.fold7.ui.theme

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Shapes
import androidx.compose.ui.unit.dp

val XeniaShapes = Shapes(
    extraSmall = RoundedCornerShape(4.dp),
    small = RoundedCornerShape(8.dp),
    medium = RoundedCornerShape(12.dp),
    large = RoundedCornerShape(16.dp),
    extraLarge = RoundedCornerShape(28.dp),
)

object XeniaShape {
    val card = RoundedCornerShape(16.dp)
    val badge = RoundedCornerShape(8.dp)
    val control = RoundedCornerShape(12.dp)
    val sheet = RoundedCornerShape(28.dp)
    val pill = RoundedCornerShape(percent = 50)
}
