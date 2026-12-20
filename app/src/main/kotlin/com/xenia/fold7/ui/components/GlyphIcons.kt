package com.xenia.fold7.ui.components

import androidx.annotation.DrawableRes
import com.xenia.fold7.R
import com.xenia.fold7.ui.theme.XeniaGlyph

/**
 * Bundled VectorDrawable for a design-system glyph. Only glyphs the app draws are copied into res/drawable (copying all
 * 62 would add UnusedResources lint warnings); a new glyph needs its ic_xenia_* file copied and a branch here.
 */
@DrawableRes
fun XeniaGlyph.iconRes(): Int = when (this) {
    XeniaGlyph.ShieldCheck -> R.drawable.ic_xenia_shield_check
    XeniaGlyph.ShieldQuestion -> R.drawable.ic_xenia_shield_question
    XeniaGlyph.ShieldX -> R.drawable.ic_xenia_shield_x
    XeniaGlyph.Hourglass -> R.drawable.ic_xenia_hourglass
    else -> error("Glyph $key ($drawableName) is not bundled in :app")
}
