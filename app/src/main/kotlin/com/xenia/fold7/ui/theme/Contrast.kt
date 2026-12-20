package com.xenia.fold7.ui.theme

import kotlin.math.pow

/** WCAG 2.x contrast math (FR-FOLD-7: AA = 4.5:1 for text, 3:1 for large text and UI components). */
object Contrast {
    fun relativeLuminance(argb: Long): Double {
        fun channel(shift: Int): Double {
            val c = ((argb shr shift) and 0xFF) / 255.0
            return if (c <= 0.03928) c / 12.92 else ((c + 0.055) / 1.055).pow(2.4)
        }
        return 0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
    }

    fun ratio(foreground: Long, background: Long): Double {
        val a = relativeLuminance(foreground)
        val b = relativeLuminance(background)
        return (maxOf(a, b) + 0.05) / (minOf(a, b) + 0.05)
    }

    const val AA_TEXT = 4.5
    const val AA_UI = 3.0
}
