package com.xenia.fold7.emulation

import android.content.pm.ActivityInfo

/**
 * Requests sensor-landscape while the emulation screen is shown (the Vulkan presenter cannot pre-rotate) and puts the
 * previous request back afterwards.
 */
class OrientationLock(private val get: () -> Int, private val set: (Int) -> Unit) {
    private var saved: Int? = null

    fun lock() {
        if (saved != null) return
        saved = get()
        set(ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE)
    }

    fun restore() {
        saved?.let(set)
        saved = null
    }
}
