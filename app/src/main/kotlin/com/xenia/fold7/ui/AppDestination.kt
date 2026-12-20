package com.xenia.fold7.ui

/** Top-level shell destinations. */
enum class AppDestination(val route: String, val label: String, val glyph: String) {
    Library("library", "Library", "L"),
    Play("play", "Play", "P"),
    Drivers("drivers", "Drivers", "D"),
    Controller("controller", "Controller", "C"),
    Performance("performance", "Performance", "T"),
}
