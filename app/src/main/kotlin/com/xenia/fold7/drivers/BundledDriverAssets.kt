package com.xenia.fold7.drivers

import java.io.IOException
import java.io.InputStream

/**
 * The driver ZIPs packaged in the APK (ZIP files under `assets/drivers/`). The app never trusts the manifest alone: a bundled driver is
 * only ever shown as Verified after its *packaged bytes* were hashed here and matched the manifest pin, and native then
 * re-verified the same digest on import ([com.xenia.fold7.nativebridge.DriverBridge.importZip] with the pin as expected SHA-256).
 */
interface BundledDriverAssets {
    /** Streams the packaged ZIP for hashing, or null when it is not packaged in this build. */
    fun openStream(assetPath: String): InputStream?

    /** Opens a fresh read-only fd on the packaged ZIP and detaches it; ownership transfers to native on import. */
    @Throws(IOException::class)
    fun openDetachedFd(assetPath: String): Int

    /** No packaged drivers (default; nothing can become Verified). */
    object None : BundledDriverAssets {
        override fun openStream(assetPath: String): InputStream? = null

        override fun openDetachedFd(assetPath: String): Int = throw IOException("no bundled driver assets")
    }
}
