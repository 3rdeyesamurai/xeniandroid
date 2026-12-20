package com.xenia.fold7.library

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.core.net.toUri
import android.os.ParcelFileDescriptor
import androidx.activity.result.contract.ActivityResultContract

/**
 * SAF Document Tree picker. Read-only by design: we request read + persistable + prefix grants and never a write
 * grant (least privilege, FR-LIB-5; no MANAGE_EXTERNAL_STORAGE).
 */
object TreePickerSpec {
    const val ACTION = Intent.ACTION_OPEN_DOCUMENT_TREE
    const val FLAGS = Intent.FLAG_GRANT_READ_URI_PERMISSION or
        Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION or
        Intent.FLAG_GRANT_PREFIX_URI_PERMISSION

    /** Flag used for `takePersistableUriPermission` - read only. */
    const val TAKE_FLAGS = Intent.FLAG_GRANT_READ_URI_PERMISSION
}

class OpenGameTreeContract : ActivityResultContract<Unit, Uri?>() {
    override fun createIntent(context: Context, input: Unit): Intent =
        Intent(TreePickerSpec.ACTION).addFlags(TreePickerSpec.FLAGS)

    override fun parseResult(resultCode: Int, intent: Intent?): Uri? =
        if (resultCode == android.app.Activity.RESULT_OK) intent?.data else null
}

/** Persisted tree grants; `ContentResolver.persistedUriPermissions` is the source of truth, so folders survive reboot. */
interface TreePermissionGateway {
    fun takePersistableRead(treeUri: String)

    fun release(treeUri: String)

    /** Tree URIs with a persisted read grant. */
    fun persistedTrees(): List<String>
}

class ContentResolverTreeGateway(private val context: Context) : TreePermissionGateway {
    override fun takePersistableRead(treeUri: String) {
        context.contentResolver.takePersistableUriPermission(treeUri.toUri(), TreePickerSpec.TAKE_FLAGS)
    }

    override fun release(treeUri: String) {
        context.contentResolver.releasePersistableUriPermission(treeUri.toUri(), TreePickerSpec.TAKE_FLAGS)
    }

    override fun persistedTrees(): List<String> = context.contentResolver.persistedUriPermissions
        .filter { it.isReadPermission }
        .map { it.uri.toString() }
        .filter { android.provider.DocumentsContract.isTreeUri(it.toUri()) }
}

/** `ContentResolver`-backed [FileDescriptorSource]: read-only `ParcelFileDescriptor` -> detached fd. */
class ContentResolverFdSource(private val context: Context) : FileDescriptorSource {
    override fun open(uriKey: String): DetachableFd? {
        val pfd = try {
            context.contentResolver.openFileDescriptor(uriKey.toUri(), "r")
        } catch (e: java.io.FileNotFoundException) {
            null
        } catch (e: SecurityException) {
            null
        } ?: return null
        return object : DetachableFd {
            override val sizeBytes: Long get() = pfd.statSize

            override fun detachFd(): Int = pfd.detachFd()

            override fun close() = pfd.close()
        }
    }

    override fun closeRaw(fd: Int) {
        ParcelFileDescriptor.adoptFd(fd).close()
    }
}
