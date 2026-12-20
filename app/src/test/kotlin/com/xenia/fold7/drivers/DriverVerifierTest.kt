package com.xenia.fold7.drivers

import com.xenia.fold7.nativebridge.DriverVerifyStatus
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test

class DriverVerifierTest {
    private val goodBytes = "pinned-turnip-bytes".toByteArray()
    private val goodSha = Sha256.hexOf(goodBytes)
    private val otherSha = Sha256.hexOf("something-else".toByteArray())

    private fun manifest(pinnedSha: String?): DriverManifest {
        val base = File("src/main/assets/drivers/bundled-turnip-a8xx.manifest.json").readText()
        val text = if (pinnedSha == null) base else base.replace("PENDING_M0_ARTIFACT_PIN", pinnedSha).replace("pending_m0_artifact_pin", "pinned")
        return (DriverManifestParser.parse(text) as ManifestParseResult.Success).manifest
    }

    @Test
    fun verifiedWhenDigestMatchesPinnedEntry() {
        val r = DriverVerifier.classify(goodSha, manifest(goodSha))
        assertEquals(DriverVerifyStatus.Verified, r.status)
        assertEquals("turnip-a8xx-bundled-v1", r.matchedDriverId)
    }

    @Test
    fun unverifiedWhenUserImportIsNotInManifest() {
        val r = DriverVerifier.classify(otherSha, manifest(goodSha))
        assertEquals(DriverVerifyStatus.Unverified, r.status)
    }

    @Test
    fun mismatchWhenClaimingPinnedIdentityWithWrongDigest() {
        val r = DriverVerifier.classify(otherSha, manifest(goodSha), claimedDriverId = "turnip-a8xx-bundled-v1")
        assertEquals(DriverVerifyStatus.Mismatch, r.status)
    }

    @Test
    fun mismatchWhenUserSuppliedExpectedDigestDiffers() {
        assertEquals(DriverVerifyStatus.Mismatch, DriverVerifier.classify(otherSha, manifest(null), expectedSha256 = goodSha).status)
        assertEquals(DriverVerifyStatus.Unverified, DriverVerifier.classify(goodSha, manifest(null), expectedSha256 = goodSha.uppercase()).status)
    }

    @Test
    fun pendingPinIsUnverifiedNotMismatchForTheBundledClaim() {
        val r = DriverVerifier.classify(otherSha, manifest(null), claimedDriverId = "turnip-a8xx-bundled-v1")
        assertEquals(DriverVerifyStatus.Unverified, r.status)
    }

    @Test
    fun verifiedBeatsAWrongExpectedDigest() {
        // Hash is in the manifest: it is the known-good build regardless of what the user typed.
        assertEquals(DriverVerifyStatus.Verified, DriverVerifier.classify(goodSha, manifest(goodSha), expectedSha256 = otherSha).status)
    }

    @Test
    fun rejectsMalformedDigest() {
        assertThrows(IllegalArgumentException::class.java) { DriverVerifier.classify("abc", manifest(null)) }
    }
}
