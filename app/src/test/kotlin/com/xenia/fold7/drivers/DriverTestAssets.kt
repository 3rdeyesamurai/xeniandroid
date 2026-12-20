package com.xenia.fold7.drivers

import java.io.ByteArrayInputStream
import java.io.File
import java.io.IOException
import java.io.InputStream

/** The canonical bundled manifest and its variants used across driver tests. */
object DriverTestAssets {
    const val BUNDLED_ID = "turnip-a8xx-v26.0.0-rc08"
    const val REAL_PIN = "27e400a39cae06ac22695d74b837449868f712c679662c5793776bd575eca3bd"

    val realManifest: String = File("src/main/assets/drivers/driver-manifest.json").readText()
    val bundledZip = File("src/main/assets/drivers/turnip-a8xx-pinned.zip")

    /** The real manifest with the pin removed, as it was before the artifact was pinned. */
    val pendingManifest: String = realManifest
        .replace(REAL_PIN, "PENDING_M0_ARTIFACT_PIN")
        .replace("\"sha256_status\": \"pinned\"", "\"sha256_status\": \"pending_m0_artifact_pin\"")

    fun pinnedTo(sha: String): String = realManifest.replace(REAL_PIN, sha)
}

/** Serves fixed bytes as the packaged bundled ZIP; records fd opens. */
class FakeBundledAssets(private val bytes: ByteArray?, private val fd: Int = 77) : BundledDriverAssets {
    var fdOpens = 0
    var failFd = false

    override fun openStream(assetPath: String): InputStream? = bytes?.let { ByteArrayInputStream(it) }

    override fun openDetachedFd(assetPath: String): Int {
        if (failFd) throw IOException("fd boom")
        fdOpens++
        return fd
    }
}
