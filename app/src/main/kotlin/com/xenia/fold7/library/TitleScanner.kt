package com.xenia.fold7.library

import android.content.Context
import android.net.Uri
import androidx.core.net.toUri
import android.provider.DocumentsContract

enum class TitleFormat(val label: String) { Iso("ISO"), Xex("XEX"), Package("GoD/Arcade package"), Unknown("Unknown") }

data class TitleEntry(
    val name: String,
    val documentUri: String,
    val sizeBytes: Long,
    val format: TitleFormat,
) {
    /** A file in the app's own games folder: [documentUri] is an absolute path and needs no SAF registration. */
    val isLocal: Boolean get() = documentUri.startsWith("/")
}

/** One file or directory reported by a tree lister. */
data class TreeNode(val name: String, val documentUri: String, val isDirectory: Boolean, val sizeBytes: Long)

interface TreeLister {
    fun children(parentUri: String?, treeUri: String): List<TreeNode>
}

/** Games-on-Demand and Arcade packages are extensionless files that start with LIVE, PIRS or "CON " (four bytes, nothing more is read). */
object PackageMagic {
    private val MAGICS = listOf("LIVE", "PIRS", "CON ").map { it.toByteArray(Charsets.US_ASCII) }

    fun isPackage(path: String): Boolean {
        val head = ByteArray(4)
        val read = try {
            java.io.FileInputStream(path).use { it.readNBytes(head, 0, 4) }
        } catch (e: java.io.IOException) {
            return false
        }
        return read == 4 && MAGICS.any { it.contentEquals(head) }
    }
}

/**
 * Kotlin-side candidate discovery. Folders picked through the storage access framework list `.iso` files by extension.
 * The app's own games folder (absolute paths) also lists a loose `.xex` and extensionless packages found by their magic
 * bytes. A loose `.xex` from a picked folder is not listed: launched through a descriptor it cannot see its sibling files.
 * Real format/Title ID detection (reasons per FR-LIB-6) is `xex_iso_reader::xe_reader_probe`'s job.
 */
object TitleScanner {
    const val MAX_DEPTH = 6
    const val MAX_ENTRIES = 5_000

    /** Shown wherever a picked folder could be expected to offer a loose executable. */
    const val XEX_NEEDS_FOLDER_NOTE =
        "A loose .xex needs its whole folder, which a picked folder cannot provide. Use a disc image (.iso), or put the game folder in the app's games folder."

    fun formatOf(fileName: String): TitleFormat = when (fileName.substringAfterLast('.', "").lowercase()) {
        "iso" -> TitleFormat.Iso
        "xex" -> TitleFormat.Xex
        else -> TitleFormat.Unknown
    }

    /** Depth-limited, entry-capped walk so a hostile or huge tree cannot hang the scan. Results sorted by name. */
    fun scan(treeUri: String, lister: TreeLister, isPackage: (String) -> Boolean = PackageMagic::isPackage): List<TitleEntry> {
        val local = treeUri.startsWith("/") || java.io.File(treeUri).isAbsolute
        val out = mutableListOf<TitleEntry>()
        var seen = 0
        fun walk(parent: String?, depth: Int) {
            if (depth > MAX_DEPTH) return
            for (node in lister.children(parent, treeUri)) {
                if (++seen > MAX_ENTRIES) return
                if (node.isDirectory) {
                    walk(node.documentUri, depth + 1)
                } else {
                    val format = when (val byName = formatOf(node.name)) {
                        TitleFormat.Xex -> if (local) byName else TitleFormat.Unknown
                        TitleFormat.Unknown ->
                            if (local && '.' !in node.name && isPackage(node.documentUri)) TitleFormat.Package else byName
                        else -> byName
                    }
                    if (format != TitleFormat.Unknown) out += TitleEntry(node.name, node.documentUri, node.sizeBytes, format)
                }
            }
        }
        walk(null, 0)
        return out.sortedBy { it.name.lowercase() }
    }
}

class DocumentsContractLister(private val context: Context) : TreeLister {
    override fun children(parentUri: String?, treeUri: String): List<TreeNode> {
        val tree = treeUri.toUri()
        val parentId = parentUri?.let { DocumentsContract.getDocumentId(it.toUri()) } ?: DocumentsContract.getTreeDocumentId(tree)
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(tree, parentId)
        val projection = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
            DocumentsContract.Document.COLUMN_SIZE,
        )
        val nodes = mutableListOf<TreeNode>()
        try {
            context.contentResolver.query(childrenUri, projection, null, null, null)?.use { c ->
                while (c.moveToNext()) {
                    val id = c.getString(0)
                    nodes += TreeNode(
                        name = c.getString(1) ?: id,
                        documentUri = DocumentsContract.buildDocumentUriUsingTree(tree, id).toString(),
                        isDirectory = c.getString(2) == DocumentsContract.Document.MIME_TYPE_DIR,
                        sizeBytes = if (c.isNull(3)) -1 else c.getLong(3),
                    )
                }
            }
        } catch (e: SecurityException) {
            // Grant revoked since the last scan: report an empty folder, the UI shows it as inaccessible.
        } catch (e: IllegalArgumentException) {
        }
        return nodes
    }
}

/**
 * Lists a directory in the app's own external files dir. A node's [TreeNode.documentUri] is its absolute path, which
 * starts with '/' and is passed to native directly as the launch key (no SAF registration).
 */
class FileTreeLister : TreeLister {
    override fun children(parentUri: String?, treeUri: String): List<TreeNode> {
        val dir = java.io.File(parentUri ?: treeUri)
        return dir.listFiles().orEmpty().map { TreeNode(it.name, it.absolutePath, it.isDirectory, if (it.isDirectory) -1 else it.length()) }
    }
}
