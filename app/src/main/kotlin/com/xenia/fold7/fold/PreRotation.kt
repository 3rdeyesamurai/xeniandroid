package com.xenia.fold7.fold

/**
 * Pre-rotation contract for the **final presenter blit only** (FR-FOLD-2, AC-FOLD-3.1).
 *
 * Rules the shell must honour:
 * 1. The Vulkan swapchain is created with `preTransform = currentTransform`; that value is read natively from
 *    `vkGetPhysicalDeviceSurfaceCapabilitiesKHR` (swapchain rebuild in system-design.md 3.2). Kotlin never invents it.
 * 2. The rotation is applied by the presenter blit shader via a uniform; the emulated render path (FBOs, eDRAM,
 *    resolve) is never rotated.
 * 3. Compose/View layers do not rotate or counter-rotate the game surface (`SurfaceView` stays untransformed).
 *
 * Values mirror `VkSurfaceTransformFlagBitsKHR` so they can cross JNI unchanged if Backend wants them.
 */
enum class SurfaceTransform(val vkBit: Int, val degreesClockwise: Int) {
    Identity(0x1, 0),
    Rotate90(0x2, 90),
    Rotate180(0x4, 180),
    Rotate270(0x8, 270),
    ;

    /** 90/270 swap width and height of the swapchain extent relative to the window. */
    val swapsExtent: Boolean get() = this == Rotate90 || this == Rotate270

    companion object {
        fun fromVkBits(bits: Int): SurfaceTransform? = entries.firstOrNull { it.vkBit == bits }

        /**
         * Advisory only: Android reports the transform that counters the display rotation, so
         * `Surface.ROTATION_90` (value 1) pairs with [Rotate270] and `ROTATION_270` (3) with [Rotate90].
         * The native `currentTransform` is authoritative; this is for diagnostics and UI hints.
         */
        fun advisoryForDisplayRotation(surfaceRotation: Int): SurfaceTransform? = when (surfaceRotation) {
            0 -> Identity
            1 -> Rotate270
            2 -> Rotate180
            3 -> Rotate90
            else -> null
        }
    }
}

/** Row-major 2x2 rotation matrix (m00, m01, m10, m11) for the presenter blit uniform. */
data class BlitMatrix(val m00: Int, val m01: Int, val m10: Int, val m11: Int)

object PreRotation {
    /** Swapchain extent for a window of [windowW] x [windowH] under [transform]. */
    fun swapchainExtent(windowW: Int, windowH: Int, transform: SurfaceTransform): Pair<Int, Int> =
        if (transform.swapsExtent) windowH to windowW else windowW to windowH

    /** Integer rotation matrix (exact; sin/cos of multiples of 90 degrees are 0 or +-1) rotating by the transform angle. */
    fun blitMatrix(transform: SurfaceTransform): BlitMatrix = when (transform) {
        SurfaceTransform.Identity -> BlitMatrix(1, 0, 0, 1)
        SurfaceTransform.Rotate90 -> BlitMatrix(0, -1, 1, 0)
        SurfaceTransform.Rotate180 -> BlitMatrix(-1, 0, 0, -1)
        SurfaceTransform.Rotate270 -> BlitMatrix(0, 1, -1, 0)
    }
}
