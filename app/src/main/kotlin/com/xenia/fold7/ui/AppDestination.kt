package com.xenia.fold7.ui

import androidx.annotation.DrawableRes
import com.xenia.fold7.R

/**
 * Top-level shell destinations in the canonical navigation order and with the canonical labels (ED lock 2):
 * Library, Drivers, Thermal, Controller, Play. Icons are the UI/UX Design Engineer's VectorDrawables; the label is
 * always visible, so the icon is decorative.
 */
enum class AppDestination(val route: String, val label: String, @DrawableRes val iconRes: Int) {
    Library("library", "Library", R.drawable.ic_xenia_library),
    Drivers("drivers", "Drivers", R.drawable.ic_xenia_chip),
    Thermal("thermal", "Thermal", R.drawable.ic_xenia_thermometer),
    Controller("controller", "Controller", R.drawable.ic_xenia_gamepad),
    Play("play", "Play", R.drawable.ic_xenia_play),
}
