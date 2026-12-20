package com.xenia.fold7.drivers

import com.xenia.fold7.nativebridge.DriverVerifyStatus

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
 * - **Unverified**: user-imported, hash not in the manifest, no contradicting claim. Also used for the bundled
 *   artifact while its pin is still `PENDING_M0_ARTIFACT_PIN`.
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
            return if (claimed.hasPinnedSha) {
                VerificationOutcome(
                    DriverVerifyStatus.Mismatch,
                    claimed.driverId,
                    "SHA-256 does not match the pinned digest for ${claimed.driverId}",
                )
            } else {
                VerificationOutcome(
                    DriverVerifyStatus.Unverified,
                    claimed.driverId,
                    "Known-good digest for ${claimed.driverId} is not pinned yet (${DriverManifestParser.PENDING_PIN})",
                )
            }
        }
        return VerificationOutcome(DriverVerifyStatus.Unverified, null, "Not in the known-good manifest")
    }
}
