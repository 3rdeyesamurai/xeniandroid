package com.xenia.fold7.drivers

import android.content.Context
import android.os.ParcelFileDescriptor
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException
import java.io.InputStream

/**
 * [BundledDriverAssets] over the APK's `assets/`. Native needs a POSIX fd, so the asset is copied once into app-private cache,
 * opened read-only, the fd detached for native, and the copy unlinked (the fd stays valid). Nothing leaves app-private storage.
 */
class AssetBundledDriverAssets(private val context: Context) : BundledDriverAssets {
    override fun openStream(assetPath: String): InputStream? = try {
        context.assets.open(assetPath)
    } catch (e: FileNotFoundException) {
        null
    }

    override fun openDetachedFd(assetPath: String): Int {
        val dir = File(context.cacheDir, "bundled-drivers").apply { mkdirs() }
        val copy = File(dir, assetPath.substringAfterLast('/'))
        try {
            (openStream(assetPath) ?: throw IOException("asset $assetPath missing")).use { input ->
                copy.outputStream().use { input.copyTo(it) }
            }
            return ParcelFileDescriptor.open(copy, ParcelFileDescriptor.MODE_READ_ONLY).detachFd()
        } finally {
            copy.delete()
        }
    }
}
