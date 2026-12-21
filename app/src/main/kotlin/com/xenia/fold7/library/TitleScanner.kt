package com.xenia.fold7.library

import android.content.Context
import android.net.Uri
import androidx.core.net.toUri
import android.provider.DocumentsContract

enum class TitleFormat(val label: String) { Iso("ISO"), Xex("XEX"), Unknown("Unknown") }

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

/**
 * Kotlin-side candidate discovery by extension only. Real format/Title ID detection (ISO/GOD/XEX headers, unreadable
 * reasons per FR-LIB-6) is `xex_iso_reader::xe_reader_probe`'s job once Backend M1 lands; GOD packages have no
 * extension and are not enumerated here.
 */
object TitleScanner {
    const val MAX_DEPTH = 6
    const val MAX_ENTRIES = 5_000

    fun formatOf(fileName: String): TitleFormat = when (fileName.substringAfterLast('.', "").lowercase()) {
        "iso" -> TitleFormat.Iso
        "xex" -> TitleFormat.Xex
        else -> TitleFormat.Unknown
    }

    /** Depth-limited, entry-capped walk so a hostile or huge tree cannot hang the scan. Results sorted by name. */
    fun scan(treeUri: String, lister: TreeLister): List<TitleEntry> {
        val out = mutableListOf<TitleEntry>()
        var seen = 0
        fun walk(parent: String?, depth: Int) {
            if (depth > MAX_DEPTH) return
            for (node in lister.children(parent, treeUri)) {
                if (++seen > MAX_ENTRIES) return
                if (node.isDirectory) {
                    walk(node.documentUri, depth + 1)
                } else {
                    val format = formatOf(node.name)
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
