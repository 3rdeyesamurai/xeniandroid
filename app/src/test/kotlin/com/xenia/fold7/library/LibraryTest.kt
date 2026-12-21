package com.xenia.fold7.library

import com.xenia.fold7.nativebridge.fake.FakeSafVfsBridge
import com.xenia.fold7.testutil.MainDispatcherRule
import kotlinx.coroutines.Dispatchers
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

class LibraryTest {
    @get:Rule val main = MainDispatcherRule()

    private class FakeGateway(initial: List<String> = emptyList()) : TreePermissionGateway {
        val trees = initial.toMutableList()
        var throwOnTake = false
        val taken = mutableListOf<String>()

        override fun takePersistableRead(treeUri: String) {
            if (throwOnTake) throw SecurityException("denied")
            taken += treeUri
            if (treeUri !in trees) trees += treeUri
        }

        override fun release(treeUri: String) {
            trees.remove(treeUri)
        }

        override fun persistedTrees(): List<String> = trees.toList()
    }

    private class FakeLister(val tree: Map<String?, List<TreeNode>>) : TreeLister {
        override fun children(parentUri: String?, treeUri: String): List<TreeNode> = tree[parentUri].orEmpty()
    }

    private val lister = FakeLister(
        mapOf(
            null to listOf(
                TreeNode("zeta.ISO", "doc/zeta", false, 10),
                TreeNode("games", "doc/dir", true, -1),
                TreeNode("notes.txt", "doc/notes", false, 1),
                TreeNode("Alpha.xex", "doc/alpha", false, 5),
            ),
            "doc/dir" to listOf(TreeNode("deep.iso", "doc/deep", false, 20), TreeNode("cover.png", "doc/png", false, 2)),
        ),
    )

    @Test
    fun scannerClassifiesByExtensionCaseInsensitivelyAndRecurses() {
        val titles = TitleScanner.scan("tree", lister)
        assertEquals(listOf("deep.iso", "zeta.ISO"), titles.map { it.name })
        assertEquals(listOf(TitleFormat.Iso, TitleFormat.Iso), titles.map { it.format })
    }

    @Test
    fun aLooseXexIsListedOnlyFromTheAppsOwnGamesFolder() {
        val local = TitleScanner.scan("/games", lister)
        assertEquals(listOf("Alpha.xex", "deep.iso", "zeta.ISO"), local.map { it.name })
        assertEquals(listOf(TitleFormat.Xex, TitleFormat.Iso, TitleFormat.Iso), local.map { it.format })
    }

    @Test
    fun packagesAreFoundByMagicOnlyInExtensionlessFilesOfTheOwnGamesFolder() {
        val tree = FakeLister(
            mapOf(
                null to listOf(
                    TreeNode("4D5307E6", "/games/4D5307E6", false, 100),
                    TreeNode("data0000", "/games/data0000", false, 100),
                    TreeNode("notes.txt", "/games/notes.txt", false, 1),
                    TreeNode("pkg", "/games/pkg", false, 100),
                ),
            ),
        )
        val probed = mutableListOf<String>()
        val probe: (String) -> Boolean = { probed += it; it.endsWith("4D5307E6") }
        val local = TitleScanner.scan("/games", tree, probe)
        assertEquals(listOf("4D5307E6" to TitleFormat.Package), local.map { it.name to it.format })
        assertEquals(listOf("/games/4D5307E6", "/games/data0000", "/games/pkg"), probed)
        assertTrue(TitleScanner.scan("tree", tree, probe).isEmpty())
    }

    @Test
    fun packageMagicReadsFourBytesAndRecognisesLivePirsAndCon() {
        val dir = java.nio.file.Files.createTempDirectory("pkg").toFile()
        try {
            fun file(name: String, bytes: ByteArray) = java.io.File(dir, name).also { it.writeBytes(bytes) }.path
            assertTrue(PackageMagic.isPackage(file("a", "LIVE....".toByteArray())))
            assertTrue(PackageMagic.isPackage(file("b", "PIRS....".toByteArray())))
            assertTrue(PackageMagic.isPackage(file("c", "CON ....".toByteArray())))
            assertFalse(PackageMagic.isPackage(file("d", "CONX....".toByteArray())))
            assertFalse(PackageMagic.isPackage(file("e", "LIV".toByteArray())))
            assertFalse(PackageMagic.isPackage(java.io.File(dir, "missing").path))
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun scannerIsDepthAndEntryBounded() {
        // A self-referencing directory must terminate.
        val loop = object : TreeLister {
            var calls = 0
            override fun children(parentUri: String?, treeUri: String): List<TreeNode> {
                calls++
                return listOf(TreeNode("d", "doc/d", true, -1))
            }
        }
        TitleScanner.scan("tree", loop)
        assertEquals(TitleScanner.MAX_DEPTH + 1, loop.calls)
        val wide = FakeLister(mapOf(null to List(TitleScanner.MAX_ENTRIES + 50) { TreeNode("f$it.iso", "doc/$it", false, 1) }))
        assertEquals(TitleScanner.MAX_ENTRIES, TitleScanner.scan("tree", wide).size)
    }

    private fun vm(gateway: FakeGateway, bridge: FakeSafVfsBridge = FakeSafVfsBridge(), fd: DetachableFd? = null) = LibraryViewModel(
        gateway,
        lister,
        SafFdHandoff(
            object : FileDescriptorSource {
                override fun open(uriKey: String) = fd

                override fun closeRaw(fd: Int) {}
            },
            bridge,
        ),
        Dispatchers.Unconfined,
    )

    @Test
    fun pickingATreeTakesPersistentReadPermissionAndScans() {
        val g = FakeGateway()
        val v = vm(g)
        v.onTreePicked("content://tree/A")
        assertEquals(listOf("content://tree/A"), g.taken)
        assertEquals(listOf("content://tree/A"), v.state.value.folders)
        assertEquals(2, v.state.value.titles.size)
    }

    @Test
    fun cancelledPickerChangesNothing() {
        val g = FakeGateway()
        vm(g).onTreePicked(null)
        assertTrue(g.taken.isEmpty())
    }

    @Test
    fun foldersComeFromPersistedGrantsSoTheySurviveRestart() {
        val v = vm(FakeGateway(listOf("content://tree/A")))
        assertEquals(listOf("content://tree/A"), v.state.value.folders)
        assertEquals(2, v.state.value.titles.size)
    }

    @Test
    fun securityExceptionOnTakeShowsAMessageAndKeepsStateClean() {
        val g = FakeGateway().apply { throwOnTake = true }
        val v = vm(g)
        v.onTreePicked("content://tree/A")
        assertTrue(v.state.value.folders.isEmpty())
        assertTrue(v.state.value.message!!.contains("Could not keep access"))
    }

    @Test
    fun removingAFolderReleasesItsGrant() {
        val g = FakeGateway(listOf("content://tree/A"))
        val v = vm(g)
        v.removeFolder("content://tree/A")
        assertTrue(g.trees.isEmpty())
        assertTrue(v.state.value.titles.isEmpty())
    }

    @Test
    fun prepareTitleHandsOffTheFdAndReportsSuccess() {
        val fd = object : DetachableFd {
            override val sizeBytes = 99L
            override fun detachFd() = 7
            override fun close() {}
        }
        val bridge = FakeSafVfsBridge()
        val v = vm(FakeGateway(listOf("t")), bridge, fd)
        v.prepareTitle(v.state.value.titles.first())
        assertEquals(1, bridge.registrations.size)
        assertTrue(v.state.value.lastHandoff is HandoffResult.Registered)
    }

    @Test
    fun unopenableTitleIsReportedAsUnreadable() {
        val v = vm(FakeGateway(listOf("t")), fd = null)
        v.prepareTitle(v.state.value.titles.first())
        assertTrue(v.state.value.message!!.startsWith("Unreadable"))
    }
}
