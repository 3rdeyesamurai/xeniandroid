package com.xenia.fold7.drivers

import com.xenia.fold7.nativebridge.DriverInfo
import com.xenia.fold7.nativebridge.DriverVerifyStatus
import com.xenia.fold7.ui.theme.XeniaDriverStatus
import com.xenia.fold7.ui.theme.XeniaGlyph
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** ED lock 5 and HANDOFF section 5: exact copy, glyphs, TalkBack strings and the never-claim-Verified rule. */
class DriverBadgeTest {
    private fun driver(status: DriverVerifyStatus, sha: String, bundled: Boolean) =
        DriverInfo("id", "Driver", sha, "", status, bundled)

    private val sha = "a".repeat(64)

    @Test
    fun copyAndGlyphsAreExactlyTheHandoffTable() {
        assertEquals("Verified", DriverBadgeKind.Verified.label)
        assertEquals("Unverified", DriverBadgeKind.Unverified.label)
        assertEquals("Mismatch \u2014 blocked", DriverBadgeKind.Mismatch.label)
        assertEquals("Hash pending pin", DriverBadgeKind.PendingPin.label)
        assertEquals(XeniaGlyph.ShieldCheck, DriverBadgeKind.Verified.style.glyph)
        assertEquals(XeniaGlyph.ShieldQuestion, DriverBadgeKind.Unverified.style.glyph)
        assertEquals(XeniaGlyph.ShieldX, DriverBadgeKind.Mismatch.style.glyph)
        assertEquals(XeniaGlyph.Hourglass, DriverBadgeKind.PendingPin.style.glyph)
        for (k in DriverBadgeKind.entries) assertEquals(k.label, k.style.label) // design-system label == app label
    }

    @Test
    fun talkBackStringsAreExact() {
        assertEquals("Driver status: Verified. Matches a known-good manifest entry.", DriverBadgeKind.Verified.talkBack)
        assertEquals(
            "Driver status: Unverified. Hash is not in the known-good manifest. Selecting it needs confirmation.",
            DriverBadgeKind.Unverified.talkBack,
        )
        assertEquals("Driver status: Mismatch, blocked. This driver is never loaded.", DriverBadgeKind.Mismatch.talkBack)
        assertEquals(
            "Driver status: Hash pending pin. The bundled build is not pinned yet, so it is not claimed as Verified.",
            DriverBadgeKind.PendingPin.talkBack,
        )
    }

    @Test
    fun everyBadgeHasADistinctLevelAndSilhouetteNotJustAColour() {
        assertEquals(XeniaDriverStatus.verified, DriverBadgeKind.Verified.style)
        assertEquals(4, DriverBadgeKind.entries.map { it.style.level }.toSet().size)
        assertEquals(4, DriverBadgeKind.entries.map { it.style.shape }.toSet().size)
    }

    @Test
    fun bundledWithoutPinIsPendingPinEvenIfNativeClaimsVerified() {
        assertEquals(DriverBadgeKind.PendingPin, DriverBadgeKind.of(driver(DriverVerifyStatus.Unverified, "", bundled = true)))
        assertEquals(DriverBadgeKind.PendingPin, DriverBadgeKind.of(driver(DriverVerifyStatus.Verified, "", bundled = true)))
    }

    @Test
    fun verifiedNeedsAPinnedDigestAndVerifiedStatus() {
        assertEquals(DriverBadgeKind.Verified, DriverBadgeKind.of(driver(DriverVerifyStatus.Verified, sha, bundled = true)))
        assertEquals(DriverBadgeKind.Verified, DriverBadgeKind.of(driver(DriverVerifyStatus.Verified, sha, bundled = false)))
        assertEquals(DriverBadgeKind.Unverified, DriverBadgeKind.of(driver(DriverVerifyStatus.Verified, "", bundled = false)))
        assertEquals(DriverBadgeKind.Unverified, DriverBadgeKind.of(driver(DriverVerifyStatus.Unverified, sha, bundled = false)))
    }

    @Test
    fun mismatchAlwaysWins() {
        assertEquals(DriverBadgeKind.Mismatch, DriverBadgeKind.of(driver(DriverVerifyStatus.Mismatch, "", bundled = true)))
        assertEquals(DriverBadgeKind.Mismatch, DriverBadgeKind.of(driver(DriverVerifyStatus.Mismatch, sha, bundled = false)))
    }

    @Test
    fun confirmationAndBlockingFollowTheKind() {
        assertFalse(DriverBadgeKind.Verified.requiresConfirmation)
        assertTrue(DriverBadgeKind.Unverified.requiresConfirmation)
        assertTrue(DriverBadgeKind.PendingPin.requiresConfirmation)
        assertFalse(DriverBadgeKind.Mismatch.requiresConfirmation)
        assertTrue(DriverBadgeKind.Mismatch.isBlocked)
        assertFalse(DriverBadgeKind.PendingPin.isBlocked)
    }

    @Test
    fun everyBadgeGlyphIsABundledVectorDrawable() {
        for (k in DriverBadgeKind.entries) {
            val name = k.style.glyph.drawableName
            assertTrue("$name missing from res/drawable", File("src/main/res/drawable/$name.xml").isFile)
        }
    }
}
