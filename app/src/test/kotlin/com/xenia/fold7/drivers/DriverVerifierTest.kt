package com.xenia.fold7.drivers

import com.xenia.fold7.nativebridge.DriverVerifyStatus
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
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
}
