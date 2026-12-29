package com.xenia.fold7.ui

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * A collapsible's expanded state is saved per lazy item. An unkeyed item is saved by index, so a conditional item above it
 * (key-capture panel, manifest error) would hand it another section's state. Every lazy item on a screen that hosts
 * collapsibles therefore needs a key, and literal keys must be unique within the screen.
 */
class CollapsibleLazyKeysPolicyTest {
    private val screens = File("src/main/kotlin").walkTopDown()
        .filter { it.extension == "kt" && "/ui/components/" !in it.invariantSeparatorsPath }
        .filter { it.readText().let { src -> "LazyColumn" in src && "Collapsible" in src } }
        .toList()

    private val lazyItemCall = Regex("""\b(item|items|itemsIndexed)\s*[({]""")

    @Test
    fun policyCoversTheCollapsibleScreens() {
        val names = screens.map { it.name }.toSet()
        assertTrue(names.toString(), names.containsAll(setOf("LibraryScreen.kt", "DriverManagerScreen.kt", "ControllerScreen.kt")))
    }

    @Test
    fun everyLazyItemHasAKey() {
        val unkeyed = screens.flatMap { f ->
            f.readLines().withIndex()
                .filter { (_, line) -> lazyItemCall.containsMatchIn(line) && !Regex("""\bkey\s*=""").containsMatchIn(line) }
                .map { (i, line) -> "${f.name}:${i + 1}: ${line.trim()}" }
        }
        assertEquals(emptyList<String>(), unkeyed)
    }

    @Test
    fun literalKeysAreUniquePerScreen() {
        for (f in screens) {
            val keys = Regex("""\bkey\s*=\s*"([^"]+)"""").findAll(f.readText()).map { it.groupValues[1] }.toList()
            assertEquals("${f.name} duplicate keys", keys.distinct(), keys)
        }
    }
}
