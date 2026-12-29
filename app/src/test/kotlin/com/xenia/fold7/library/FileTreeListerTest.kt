package com.xenia.fold7.library

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class FileTreeListerTest {
    @get:Rule val tmp = TemporaryFolder()

    @Test
    fun theLocalGamesFolderUsesTheScannersExtensionFilter() {
        tmp.root.resolve("b.xex").writeBytes(ByteArray(3))
        tmp.root.resolve("a.ISO").writeBytes(ByteArray(5))
        tmp.root.resolve("notes.txt").writeText("x")
        tmp.root.resolve("sub").mkdir()
        tmp.root.resolve("sub/c.iso").writeBytes(ByteArray(7))
        val titles = TitleScanner.scan(tmp.root.absolutePath, FileTreeLister())
        assertEquals(listOf("a.ISO", "b.xex", "c.iso"), titles.map { it.name })
        assertEquals(listOf(5L, 3L, 7L), titles.map { it.sizeBytes })
        assertEquals(tmp.root.resolve("a.ISO").absolutePath, titles.first().documentUri)
    }

    @Test
    fun aMissingFolderIsEmpty() {
        assertTrue(TitleScanner.scan(tmp.root.resolve("none").absolutePath, FileTreeLister()).isEmpty())
    }

    @Test
    fun onlyAbsolutePathsAreLocal() {
        assertTrue(TitleEntry("a", "/x/a.iso", 1, TitleFormat.Iso).isLocal)
        assertFalse(TitleEntry("a", "content://x/a", 1, TitleFormat.Iso).isLocal)
    }
}
