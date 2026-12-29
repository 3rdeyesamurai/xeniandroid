package com.xenia.fold7.drivers

import com.xenia.fold7.nativebridge.DriverVerifyStatus
import java.io.InputStream
import java.util.zip.ZipInputStream

data class VerificationOutcome(
    val status: DriverVerifyStatus,
    val matchedDriverId: String?,
    /** Human-readable explanation for the badge sheet. */
    val reason: String,
)

/**
 * FR-DRV-2 classification of a package hash against the known-good manifest.
 *
 * - **Verified**: SHA-256 equals a pinned known-good entry.
 * - **Mismatch** (blocked): the package claims a known-good identity ([claimedDriverId], i.e. the bundled asset) or
 *   the user supplied an [expectedSha256], and the hash disagrees; a pinned digest must never be silently replaced.
 * - **Unverified**: user-imported, hash not in the manifest, no contradicting claim. Every manifest entry is pinned
 *   (the parser rejects anything else), so there is no pending-pin bypass; this matches native `turnip_loader`.
 *
 * Open point for Architect/Backend (see M0 report): the contract does not define when native reports Mismatch
 * versus Unverified for user imports; this is the Kotlin interpretation of FR-DRV-2.
 */
object DriverVerifier {
    fun classify(
        actualSha256: String,
        manifest: DriverManifest,
        claimedDriverId: String? = null,
        expectedSha256: String? = null,
    ): VerificationOutcome {
        require(Sha256.isValidHex(actualSha256)) { "actualSha256 must be 64 hex characters" }
        manifest.findBySha(actualSha256)?.let {
            return VerificationOutcome(DriverVerifyStatus.Verified, it.driverId, "Matches pinned known-good ${it.displayName}")
        }
        if (expectedSha256 != null && !Sha256.matches(expectedSha256, actualSha256)) {
            return VerificationOutcome(DriverVerifyStatus.Mismatch, null, "SHA-256 differs from the expected value you supplied")
        }
        val claimed = claimedDriverId?.let(manifest::findById)
        if (claimed != null) {
            return VerificationOutcome(
                DriverVerifyStatus.Mismatch,
                claimed.driverId,
                "SHA-256 does not match the pinned digest for ${claimed.driverId}",
            )
        }
        return VerificationOutcome(DriverVerifyStatus.Unverified, null, "Not in the known-good manifest")
    }

    /**
     * ADR-0013 decision 4.1, mirrored for the pre-import preview only: a package must carry exactly one shared library.
     * Returns the refusal reason when [zip] holds more than one library, else null. A non-directory entry is a library when
     * its name ends in `.so` (ASCII case ignored, any directory) or [hasElfMagic] finds the ELF magic in its first
     * [ELF_SCAN_BYTES] uncompressed bytes.
     *
     * Native also counts an entry whose Unix mode has an execute bit. That mode is in the central directory's external
     * attributes, which [ZipInputStream] never reads (it walks the local headers), so this preview cannot apply it.
     *
     * Native `turnip_loader::zip_safe` stays authoritative: a ZIP this scan cannot read, or one past the native size limits,
     * returns null and is left to native.
     */
    fun singleLibraryProblem(zip: InputStream): String? {
        var libraries = 0
        var entries = 0
        var total = 0L
        val buf = ByteArray(SCAN_BUFFER_BYTES)
        val head = ByteArray(ELF_SCAN_BYTES)
        try {
            ZipInputStream(zip).use { z ->
                while (true) {
                    val e = z.nextEntry ?: break
                    if (++entries > MAX_ENTRIES) return null
                    if (e.isDirectory) continue
                    var headLen = 0
                    while (true) {
                        val n = z.read(buf)
                        if (n < 0) break
                        val take = minOf(n, head.size - headLen)
                        if (take > 0) {
                            System.arraycopy(buf, 0, head, headLen, take)
                            headLen += take
                        }
                        total += n
                        if (total > MAX_UNCOMPRESSED_BYTES) return null
                    }
                    if (hasSharedObjectName(e.name) || hasElfMagic(head, headLen)) libraries++
                }
            }
        } catch (e: java.io.IOException) {
            return null
        } catch (e: IllegalArgumentException) {
            return null
        }
        return if (libraries > 1) MULTIPLE_LIBRARIES_REASON else null
    }

    /** `.so` at the end of [name], comparing ASCII letters only (so `ſ`, which upper-cases to `S`, does not count). */
    internal fun hasSharedObjectName(name: String): Boolean {
        if (name.length < 3) return false
        val dot = name[name.length - 3]
        val s = name[name.length - 2]
        val o = name[name.length - 1]
        return dot == '.' && (s == 's' || s == 'S') && (o == 'o' || o == 'O')
    }

    /** The ELF magic at any offset that is a multiple of 4 within the first [length] bytes of [bytes]. */
    internal fun hasElfMagic(bytes: ByteArray, length: Int): Boolean {
        var offset = 0
        while (offset + ELF_MAGIC.size <= length) {
            if (ELF_MAGIC.indices.all { bytes[offset + it] == ELF_MAGIC[it] }) return true
            offset += 4
        }
        return false
    }

    const val MULTIPLE_LIBRARIES_REASON = "package carries more than one shared library; only single-library Turnip packages are supported"

    /** The native package limits (ADR-0004 decision 4): at most 32 entries and 64 MiB uncompressed. */
    private const val MAX_ENTRIES = 32
    private const val MAX_UNCOMPRESSED_BYTES = 64L * 1024 * 1024
    private const val SCAN_BUFFER_BYTES = 64 * 1024

    /** How far into each entry native looks for the ELF magic. */
    internal const val ELF_SCAN_BYTES = 65_536
    private val ELF_MAGIC = byteArrayOf(0x7F, 'E'.code.toByte(), 'L'.code.toByte(), 'F'.code.toByte())
}
