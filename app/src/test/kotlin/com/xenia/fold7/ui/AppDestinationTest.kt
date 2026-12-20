package com.xenia.fold7.ui

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** ED lock 2: canonical navigation labels and order. */
class AppDestinationTest {
    @Test
    fun labelsAreCanonicalAndInOrder() {
        assertEquals(listOf("Library", "Drivers", "Thermal", "Controller", "Play"), AppDestination.entries.map { it.label })
    }

    @Test
    fun thereIsNoPerformanceTab() {
        assertFalse(AppDestination.entries.any { it.label.contains("Performance", ignoreCase = true) })
        assertFalse(AppDestination.entries.any { it.route.contains("performance", ignoreCase = true) })
    }

    @Test
    fun routesAndIconsAreUnique() {
        assertEquals(AppDestination.entries.size, AppDestination.entries.map { it.route }.toSet().size)
        assertEquals(AppDestination.entries.size, AppDestination.entries.map { it.iconRes }.toSet().size)
    }

    @Test
    fun everyIconIsTheDesignedVectorDrawable() {
        val expected = mapOf(
            AppDestination.Library to "ic_xenia_library",
            AppDestination.Play to "ic_xenia_play",
            AppDestination.Drivers to "ic_xenia_chip",
            AppDestination.Controller to "ic_xenia_gamepad",
            AppDestination.Thermal to "ic_xenia_thermometer",
        )
        for ((d, name) in expected) assertTrue("$name missing for ${d.label}", File("src/main/res/drawable/$name.xml").isFile)
        assertEquals(expected.keys, AppDestination.entries.toSet())
    }
}
