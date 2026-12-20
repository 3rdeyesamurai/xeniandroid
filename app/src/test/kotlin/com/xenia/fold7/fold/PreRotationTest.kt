package com.xenia.fold7.fold

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PreRotationTest {
    @Test
    fun vkBitsMatchVkSurfaceTransformFlagBitsKHR() {
        assertEquals(listOf(0x1, 0x2, 0x4, 0x8), SurfaceTransform.entries.map { it.vkBit })
        assertEquals(SurfaceTransform.Rotate270, SurfaceTransform.fromVkBits(0x8))
        assertNull(SurfaceTransform.fromVkBits(0x10))
    }

    @Test
    fun extentSwapsOnlyForQuarterTurns() {
        assertEquals(2184 to 1968, PreRotation.swapchainExtent(2184, 1968, SurfaceTransform.Identity))
        assertEquals(1968 to 2184, PreRotation.swapchainExtent(2184, 1968, SurfaceTransform.Rotate90))
        assertEquals(2184 to 1968, PreRotation.swapchainExtent(2184, 1968, SurfaceTransform.Rotate180))
        assertEquals(1968 to 2184, PreRotation.swapchainExtent(2184, 1968, SurfaceTransform.Rotate270))
    }

    @Test
    fun blitMatricesComposeToTheirAngles() {
        fun mul(a: BlitMatrix, b: BlitMatrix) = BlitMatrix(
            a.m00 * b.m00 + a.m01 * b.m10, a.m00 * b.m01 + a.m01 * b.m11,
            a.m10 * b.m00 + a.m11 * b.m10, a.m10 * b.m01 + a.m11 * b.m11,
        )
        val i = PreRotation.blitMatrix(SurfaceTransform.Identity)
        val r90 = PreRotation.blitMatrix(SurfaceTransform.Rotate90)
        assertEquals(PreRotation.blitMatrix(SurfaceTransform.Rotate180), mul(r90, r90))
        assertEquals(PreRotation.blitMatrix(SurfaceTransform.Rotate270), mul(r90, mul(r90, r90)))
        assertEquals(i, mul(r90, PreRotation.blitMatrix(SurfaceTransform.Rotate270)))
        assertEquals(i, mul(r90, mul(r90, mul(r90, r90))))
    }

    @Test
    fun everyMatrixIsAnExactRotation() {
        for (t in SurfaceTransform.entries) {
            val m = PreRotation.blitMatrix(t)
            assertEquals("det", 1, m.m00 * m.m11 - m.m01 * m.m10)
        }
    }

    @Test
    fun advisoryDisplayRotationMapping() {
        assertEquals(SurfaceTransform.Identity, SurfaceTransform.advisoryForDisplayRotation(0))
        assertEquals(SurfaceTransform.Rotate270, SurfaceTransform.advisoryForDisplayRotation(1))
        assertEquals(SurfaceTransform.Rotate180, SurfaceTransform.advisoryForDisplayRotation(2))
        assertEquals(SurfaceTransform.Rotate90, SurfaceTransform.advisoryForDisplayRotation(3))
        assertNull(SurfaceTransform.advisoryForDisplayRotation(4))
        assertTrue(SurfaceTransform.Rotate90.swapsExtent)
    }
}
