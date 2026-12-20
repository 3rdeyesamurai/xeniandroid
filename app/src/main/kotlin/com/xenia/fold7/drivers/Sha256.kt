package com.xenia.fold7.drivers

import java.io.InputStream
import java.security.MessageDigest

object Sha256 {
    private val hex = Regex("^[0-9a-fA-F]{64}$")

    fun isValidHex(value: String): Boolean = hex.matches(value)

    /** Streams [input] (64 KiB chunks, never the whole ZIP in memory) and returns lowercase hex. Does not close [input]. */
    fun hexOf(input: InputStream): String {
        val digest = MessageDigest.getInstance("SHA-256")
        val buf = ByteArray(64 * 1024)
        while (true) {
            val n = input.read(buf)
            if (n < 0) break
            digest.update(buf, 0, n)
        }
        return digest.digest().toHex()
    }

    fun hexOf(bytes: ByteArray): String = MessageDigest.getInstance("SHA-256").digest(bytes).toHex()

    /** Case-insensitive, constant-time comparison of two hex digests. */
    fun matches(a: String, b: String): Boolean =
        MessageDigest.isEqual(a.lowercase().toByteArray(Charsets.US_ASCII), b.lowercase().toByteArray(Charsets.US_ASCII))

    private fun ByteArray.toHex(): String = joinToString("") { "%02x".format(it) }
}
