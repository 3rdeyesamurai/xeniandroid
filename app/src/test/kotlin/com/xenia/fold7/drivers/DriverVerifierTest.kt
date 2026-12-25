package com.xenia.fold7.drivers

import com.xenia.fold7.nativebridge.DriverVerifyStatus
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class DriverVerifierTest {
    private val goodBytes = "pinned-turnip-bytes".toByteArray()
    private val goodSha = Sha256.hexOf(goodBytes)
    private val otherSha = Sha256.hexOf("something-else".toByteArray())
    private val pinnedElsewhereSha = Sha256.hexOf("another-pinned-build".toByteArray())

    private fun manifest(pinnedSha: String): DriverManifest =
        (DriverManifestParser.parse(DriverTestAssets.pinnedTo(pinnedSha)) as ManifestParseResult.Success).manifest

    @Test
    fun verifiedWhenDigestMatchesPinnedEntry() {
        val r = DriverVerifier.classify(goodSha, manifest(goodSha))
        assertEquals(DriverVerifyStatus.Verified, r.status)
        assertEquals("turnip-a8xx-v26.0.0-rc08", r.matchedDriverId)
    }

    @Test
    fun unverifiedWhenUserImportIsNotInManifest() {
        val r = DriverVerifier.classify(otherSha, manifest(goodSha))
        assertEquals(DriverVerifyStatus.Unverified, r.status)
        assertNull("no known-good identity is claimed", r.matchedDriverId)
    }

    @Test
    fun mismatchWhenClaimingPinnedIdentityWithWrongDigest() {
        val r = DriverVerifier.classify(otherSha, manifest(goodSha), claimedDriverId = "turnip-a8xx-v26.0.0-rc08")
        assertEquals(DriverVerifyStatus.Mismatch, r.status)
        assertEquals("turnip-a8xx-v26.0.0-rc08", r.matchedDriverId)
    }

    @Test
    fun mismatchWhenUserSuppliedExpectedDigestDiffers() {
        // User import whose hash is not in the manifest: a differing expected digest blocks it, a matching one (any case) does not.
        val manifest = manifest(pinnedElsewhereSha)
        assertEquals(DriverVerifyStatus.Mismatch, DriverVerifier.classify(otherSha, manifest, expectedSha256 = goodSha).status)
        assertEquals(DriverVerifyStatus.Unverified, DriverVerifier.classify(goodSha, manifest, expectedSha256 = goodSha.uppercase()).status)
    }

    @Test
    fun everyKnownGoodEntryIsPinnedSoTheRealAssetNeverYieldsAnUnpinnedUnverifiedBundledClaim() {
        val real = (DriverManifestParser.parse(DriverTestAssets.realManifest) as ManifestParseResult.Success).manifest
        assertEquals(DriverVerifyStatus.Verified, DriverVerifier.classify(DriverTestAssets.REAL_PIN, real).status)
        val wrong = DriverVerifier.classify(otherSha, real, claimedDriverId = DriverTestAssets.BUNDLED_ID)
        assertEquals(DriverVerifyStatus.Mismatch, wrong.status)
    }

    @Test
    fun verifiedBeatsAWrongExpectedDigest() {
        // Hash is in the manifest: it is the known-good build regardless of what the user typed.
        assertEquals(DriverVerifyStatus.Verified, DriverVerifier.classify(goodSha, manifest(goodSha), expectedSha256 = otherSha).status)
    }

    @Test
    fun rejectsMalformedDigest() {
        assertThrows(IllegalArgumentException::class.java) { DriverVerifier.classify("abc", manifest(goodSha)) }
    }

    // ---- ADR-0013 decision 4.1 preview: one shared library per package ----

    private fun shape(bytes: ByteArray) = DriverVerifier.singleLibraryProblem(bytes.inputStream())

    @Test
    fun aSingleLibraryPackageWithMetadataPasses() {
        assertNull(shape(DriverTestZips.zip("meta.json" to "{}".toByteArray(), "vulkan.ad08xx.so" to DriverTestZips.ELF)))
    }

    @Test
    fun twoElfEntriesAreRefusedWithTheNativeReason() {
        val zip = DriverTestZips.zip("vulkan.ad08xx.so" to DriverTestZips.ELF, "lib/libhelper.so" to DriverTestZips.ELF)
        assertEquals(DriverVerifier.MULTIPLE_LIBRARIES_REASON, shape(zip))
    }

    private val text = "not a library".toByteArray()

    /** [size] filler bytes with the ELF magic written at [offset]. */
    private fun magicAt(offset: Int, size: Int = offset + 64) = ByteArray(size) { 2 }.also { DriverTestZips.ELF.copyInto(it, offset, 0, 4) }

    @Test
    fun aDotSoNameCountsWithoutTheElfMagicInAnyDirectoryAndAnyAsciiCase() {
        assertEquals(DriverVerifier.MULTIPLE_LIBRARIES_REASON, shape(DriverTestZips.zip("vulkan.ad08xx.so" to DriverTestZips.ELF, "readme.so" to text)))
        assertEquals(DriverVerifier.MULTIPLE_LIBRARIES_REASON, shape(DriverTestZips.zip("a.SO" to text, "deep/dir/b.sO" to text)))
        assertTrue(DriverVerifier.hasSharedObjectName("lib/x.So"))
        assertFalse(DriverVerifier.hasSharedObjectName("x.sox"))
        assertFalse(DriverVerifier.hasSharedObjectName("so"))
    }

    @Test
    fun onlyAsciiLettersMatchDotSo() {
        // U+017F LATIN SMALL LETTER LONG S upper-cases to 'S'; a Unicode case-insensitive compare would count it.
        assertFalse(DriverVerifier.hasSharedObjectName("a.\u017Fo"))
        assertNull(shape(DriverTestZips.zip("vulkan.ad08xx.so" to DriverTestZips.ELF, "a.\u017Fo" to text)))
    }

    @Test
    fun theElfMagicCountsWhateverTheName() {
        assertEquals(DriverVerifier.MULTIPLE_LIBRARIES_REASON, shape(DriverTestZips.zip("vulkan.ad08xx.so" to DriverTestZips.ELF, "x.bin" to DriverTestZips.ELF)))
        assertNull(shape(DriverTestZips.zip("vulkan.ad08xx.so" to DriverTestZips.ELF, "tiny" to byteArrayOf(0x7F))))
    }

    @Test
    fun theElfMagicCountsAtAnyFourByteAlignedOffsetInsideTheFirst64KiB() {
        for (offset in listOf(4, 8, 4096, DriverVerifier.ELF_SCAN_BYTES - 4)) {
            assertEquals("offset $offset", DriverVerifier.MULTIPLE_LIBRARIES_REASON, shape(DriverTestZips.zip("vulkan.ad08xx.so" to DriverTestZips.ELF, "payload.bin" to magicAt(offset))))
        }
    }

    @Test
    fun theElfMagicDoesNotCountUnalignedOrPastTheFirst64KiB() {
        for (offset in listOf(1, 2, 6, 4097, DriverVerifier.ELF_SCAN_BYTES - 3, DriverVerifier.ELF_SCAN_BYTES)) {
            assertNull("offset $offset", shape(DriverTestZips.zip("vulkan.ad08xx.so" to DriverTestZips.ELF, "payload.bin" to magicAt(offset))))
        }
        assertTrue(DriverVerifier.hasElfMagic(magicAt(8), 12))
        assertFalse("the magic must fit inside the scanned length", DriverVerifier.hasElfMagic(magicAt(8), 11))
    }

    @Test
    fun directoriesNeverCount() {
        assertNull(shape(DriverTestZips.zip("lib.so/" to ByteArray(0), "vulkan.ad08xx.so" to DriverTestZips.ELF)))
    }

    @Test
    fun unreadableOrOversizedPackagesAreLeftToNative() {
        assertNull("not a zip", shape("user-driver".toByteArray()))
        assertNull("empty", shape(ByteArray(0)))
        val many = (0..32).map { "e$it.so" to DriverTestZips.ELF }.toTypedArray()
        assertNull("past the native entry limit", shape(DriverTestZips.zip(*many)))
    }
}
