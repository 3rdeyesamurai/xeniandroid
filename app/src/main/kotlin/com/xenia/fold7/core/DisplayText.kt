package com.xenia.fold7.core

/** Text from outside the app (driver packages, the driver itself) made safe to show. */
object DisplayText {
    /**
     * Drops control characters (Unicode Cc) and format characters (Cf: bidi overrides, zero-width joiners and the like), so a
     * name cannot reorder or hide the text around it.
     */
    fun clean(text: String): String {
        val out = StringBuilder(text.length)
        var i = 0
        while (i < text.length) {
            val cp = text.codePointAt(i)
            if (!Character.isISOControl(cp) && Character.getType(cp) != Character.FORMAT.toInt()) out.appendCodePoint(cp)
            i += Character.charCount(cp)
        }
        return out.toString()
    }
}
