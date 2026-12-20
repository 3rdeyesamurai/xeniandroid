package com.xenia.fold7.drivers

import com.xenia.fold7.nativebridge.DriverInfo
import com.xenia.fold7.nativebridge.DriverVerifyStatus
import com.xenia.fold7.ui.theme.XeniaDriverStatus
import com.xenia.fold7.ui.theme.XeniaStatusStyle

/**
 * What the driver badge shows. The native [DriverVerifyStatus] has three values; the bundled build whose digest is not
 * pinned yet is a fourth *display* variant ("Hash pending pin") that still gates like Unverified (ED lock 5).
 * Text, glyph and TalkBack strings are exactly those of design/HANDOFF section 5.
 */
enum class DriverBadgeKind(val label: String, val talkBack: String) {
    Verified("Verified", "Driver status: Verified. Matches a known-good manifest entry."),
    Unverified("Unverified", "Driver status: Unverified. Hash is not in the known-good manifest. Selecting it needs confirmation."),
    Mismatch("Mismatch \u2014 blocked", "Driver status: Mismatch, blocked. This driver is never loaded."),
    PendingPin(
        "Hash pending pin",
        "Driver status: Hash pending pin. The bundled build is not pinned yet, so it is not claimed as Verified.",
    ),
    ;

    /** Selecting an unverified (including pending-pin) driver must show the confirmation dialog first. */
    val requiresConfirmation: Boolean get() = this == Unverified || this == PendingPin

    /** Mismatch is blocked before anything reaches native. */
    val isBlocked: Boolean get() = this == Mismatch

    val style: XeniaStatusStyle
        get() = when (this) {
            Verified -> XeniaDriverStatus.verified
            Unverified -> XeniaDriverStatus.unverified
            Mismatch -> XeniaDriverStatus.mismatch
            PendingPin -> XeniaDriverStatus.pendingPin
        }

    companion object {
        /**
         * Verified is only ever shown for a driver that has a pinned digest *and* a Verified status. A bundled driver
         * without a pinned digest is [PendingPin] whatever native claims, so the app can never overstate trust.
         */
        fun of(driver: DriverInfo): DriverBadgeKind = when {
            driver.status == DriverVerifyStatus.Mismatch -> Mismatch
            driver.isBundled && driver.sha256Hex.isBlank() -> PendingPin
            driver.status == DriverVerifyStatus.Verified && driver.sha256Hex.isNotBlank() -> Verified
            else -> Unverified
        }
    }
}
