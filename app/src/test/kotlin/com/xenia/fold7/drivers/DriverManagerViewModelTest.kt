package com.xenia.fold7.drivers

import com.xenia.fold7.core.InMemoryKeyValueStore
import com.xenia.fold7.nativebridge.DriverImportResult
import com.xenia.fold7.nativebridge.DriverInfo
import com.xenia.fold7.nativebridge.DriverVerifyStatus
import com.xenia.fold7.nativebridge.XeStatus
import com.xenia.fold7.nativebridge.fake.FakeDriverBridge
import com.xenia.fold7.testutil.MainDispatcherRule
import java.io.ByteArrayInputStream
import java.io.File
import java.io.IOException
import java.io.InputStream
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class DriverManagerViewModelTest {
    @get:Rule val main = MainDispatcherRule()

    private class FakeZip(val bytes: ByteArray, override val displayName: String = "drv.zip", val fd: Int = 42) : DriverZipSource {
        var fdOpens = 0
        var failStream = false

        override fun openStream(): InputStream = if (failStream) throw IOException("boom") else ByteArrayInputStream(bytes)

        override fun openDetachedFd(): Int {
            fdOpens++
            return fd
        }
    }

    private val asset = File("src/main/assets/drivers/bundled-turnip-a8xx.manifest.json").readText()
    private val pinnedBytes = "pinned-turnip-bytes".toByteArray()
    private val pinnedSha = Sha256.hexOf(pinnedBytes)
    private val pinnedManifest = asset.replace("PENDING_M0_ARTIFACT_PIN", pinnedSha).replace("pending_m0_artifact_pin", "pinned")

    /** What a user does for an Unverified driver: choose it, then accept the confirmation dialog. */
    private fun DriverManagerViewModel.activateConfirmed(id: String) {
        requestActivate(id)
        if (state.value.pendingConfirmation != null) confirmPendingActivation()
    }

    private fun vm(
        manifestJson: String = asset,
        bridge: FakeDriverBridge = FakeDriverBridge(),
        store: InMemoryKeyValueStore = InMemoryKeyValueStore(),
    ) = DriverManagerViewModel(bridge, { manifestJson }, store, "/native/lib", Dispatchers.Unconfined)

    @Test
    fun listsBundledDriverAsUnverifiedWhilePinIsPending() {
        val s = vm().state.value
        val bundled = s.registry.drivers.single()
        assertTrue(bundled.isBundled)
        assertEquals(DriverVerifyStatus.Unverified, bundled.status)
        assertTrue(s.bundledPinPending)
        assertNull(s.manifestError)
    }

    @Test
    fun listsBundledDriverAsVerifiedOncePinned() {
        val s = vm(pinnedManifest).state.value
        assertEquals(DriverVerifyStatus.Verified, s.registry.drivers.single().status)
        assertFalse(s.bundledPinPending)
    }

    @Test
    fun missingOrBrokenManifestIsReportedNotFatal() {
        assertNotNull(vm("{broken").state.value.manifestError)
        val v = vm("")
        assertNotNull(v.state.value.manifestError)
        v.importZip(FakeZip(pinnedBytes))
        assertTrue(v.state.value.message!!.startsWith("Cannot import"))
    }

    @Test
    fun importOfUnknownZipIsUnverifiedAndKeepsKotlinDigest() {
        val bridge = FakeDriverBridge()
        val v = vm(bridge = bridge)
        val zip = FakeZip("user-driver".toByteArray())
        v.importZip(zip)
        val added = v.state.value.registry.drivers.first { !it.isBundled }
        assertEquals(DriverVerifyStatus.Unverified, added.status)
        assertEquals(Sha256.hexOf("user-driver".toByteArray()), added.sha256Hex)
        assertEquals(1, zip.fdOpens)
        assertTrue(v.state.value.message!!.contains("Imported"))
    }

    @Test
    fun expectedDigestMismatchBlocksBeforeAnyNativeCallOrFdOpen() {
        val bridge = FakeDriverBridge()
        val v = vm(bridge = bridge)
        val zip = FakeZip("user-driver".toByteArray())
        v.importZip(zip, expectedSha256 = pinnedSha)
        assertEquals("fd must never be opened for a blocked ZIP", 0, zip.fdOpens)
        assertTrue(bridge.list().isEmpty())
        assertTrue(v.state.value.message!!.startsWith("Blocked"))
        assertEquals(1, v.state.value.registry.drivers.size) // bundled only
    }

    @Test
    fun malformedExpectedDigestIsRejectedUpFront() {
        val v = vm()
        v.importZip(FakeZip(pinnedBytes), expectedSha256 = "nothex")
        assertTrue(v.state.value.message!!.contains("64 hex"))
    }

    @Test
    fun nativeRejectionIsSurfacedAndNothingIsAdded() {
        val bridge = FakeDriverBridge().apply { nextImportStatus = XeStatus.DRIVER_ZIP_UNSAFE }
        val v = vm(bridge = bridge)
        v.importZip(FakeZip(pinnedBytes))
        assertTrue(v.state.value.message!!.contains("DRIVER_ZIP_UNSAFE"))
        assertEquals(1, v.state.value.registry.drivers.size)
    }

    @Test
    fun nativeDigestDisagreementBecomesMismatchAndIsBlocked() {
        val bridge = FakeDriverBridge()
        val custom = object : com.xenia.fold7.nativebridge.DriverBridge by bridge {
            override fun importZip(zipFd: Int, knownManifestJson: String) = DriverImportResult(
                XeStatus.OK,
                DriverInfo("evil", "Evil", "ff".repeat(32), "", DriverVerifyStatus.Verified, false),
            )
        }
        val v = DriverManagerViewModel(custom, { asset }, InMemoryKeyValueStore(), "/n", Dispatchers.Unconfined)
        v.importZip(FakeZip("user-driver".toByteArray()))
        assertTrue(v.state.value.registry.drivers.none { it.driverId == "evil" })
        assertTrue(v.state.value.message!!.contains("blocked"))
    }

    @Test
    fun strictestStatusWinsWhenNativeSaysVerifiedButKotlinSaysUnverified() {
        val custom = object : com.xenia.fold7.nativebridge.DriverBridge by FakeDriverBridge() {
            override fun importZip(zipFd: Int, knownManifestJson: String) = DriverImportResult(
                XeStatus.OK,
                DriverInfo("claimed", "Claimed", "", "", DriverVerifyStatus.Verified, false),
            )
        }
        val v = DriverManagerViewModel(custom, { asset }, InMemoryKeyValueStore(), "/n", Dispatchers.Unconfined)
        v.importZip(FakeZip("x".toByteArray()))
        assertEquals(DriverVerifyStatus.Unverified, v.state.value.registry.find("claimed")!!.status)
    }

    @Test
    fun unreadableZipReportsAnErrorWithoutOpeningAFd() {
        val v = vm()
        val zip = FakeZip(pinnedBytes).apply { failStream = true }
        v.importZip(zip)
        assertEquals(0, zip.fdOpens)
        assertTrue(v.state.value.message!!.startsWith("Could not read"))
    }

    @Test
    fun activateSuccessPromotesToKnownGoodAndPersists() {
        val store = InMemoryKeyValueStore()
        val bridge = FakeDriverBridge()
        val v = vm(bridge = bridge, store = store)
        v.importZip(FakeZip("one".toByteArray()))
        v.activateConfirmed("user-import-1")
        val r = v.state.value.registry
        assertEquals("user-import-1", r.activeId)
        assertEquals("user-import-1", r.lastKnownGoodId)
        assertEquals("user-import-1", store.getString(DriverManagerViewModel.KEY_LKG))
        // A new view model restores the pointers (listing comes from native, pointers from storage).
        assertEquals("user-import-1", vm(bridge = bridge, store = store).state.value.registry.activeId)
    }

    @Test
    fun failedActivationRollsBackToLastKnownGood() {
        val bridge = FakeDriverBridge()
        val v = vm(bridge = bridge)
        v.importZip(FakeZip("one".toByteArray()))
        v.importZip(FakeZip("two".toByteArray()))
        v.activateConfirmed("user-import-1")
        bridge.failingDriverIds += "user-import-2"
        v.activateConfirmed("user-import-2")
        val r = v.state.value.registry
        assertEquals("user-import-1", r.activeId)
        assertEquals("user-import-2", r.lastRollback?.fromDriverId)
        assertTrue(v.state.value.message!!.contains("rolled back to user-import-1"))
    }

    @Test
    fun sysmemToggleIsPersistedAndPropagatedToNextLoad() {
        val store = InMemoryKeyValueStore()
        val bridge = FakeDriverBridge()
        val v = vm(bridge = bridge, store = store)
        v.importZip(FakeZip("one".toByteArray()))
        assertFalse(v.state.value.registry.sysmemFallback)
        v.setSysmemFallback(true)
        assertTrue(store.getBoolean(DriverManagerViewModel.KEY_SYSMEM, false))
        v.activateConfirmed("user-import-1")
        assertEquals(true, bridge.lastSysmemFlag)
        assertTrue(vm(bridge = bridge, store = store).state.value.registry.sysmemFallback)
    }

    @Test
    fun manualRollbackSelectsLastKnownGoodNatively() {
        val bridge = FakeDriverBridge()
        val v = vm(bridge = bridge)
        v.importZip(FakeZip("one".toByteArray()))
        v.importZip(FakeZip("two".toByteArray()))
        v.activateConfirmed("user-import-1")
        v.select("user-import-2")
        v.rollback()
        assertEquals("user-import-1", v.state.value.registry.activeId)
        assertEquals("user-import-1", bridge.selected)
    }

    @Test
    fun bundledDriverCannotBeDeletedAndImportedCan() {
        val bridge = FakeDriverBridge()
        val v = vm(bridge = bridge)
        v.importZip(FakeZip("one".toByteArray()))
        v.delete("turnip-a8xx-bundled-v1")
        assertEquals(2, v.state.value.registry.drivers.size)
        v.delete("user-import-1")
        assertEquals(listOf("turnip-a8xx-bundled-v1"), v.state.value.registry.drivers.map { it.driverId })
    }

    // ---- ED lock 5: unverified / pending-pin selection needs confirmation and is never shown as Verified ----

    private val bundledId = "turnip-a8xx-bundled-v1"

    @Test
    fun selectingTheBundledPendingPinDriverShowsTheConfirmationDialogAndNeverClaimsVerified() {
        val bridge = FakeDriverBridge()
        val v = vm(bridge = bridge)
        v.requestActivate(bundledId)
        val pending = v.state.value.pendingConfirmation
        assertNotNull("confirmation dialog must be requested", pending)
        assertEquals(bundledId, pending!!.driverId)
        assertEquals(DriverBadgeKind.PendingPin, pending.kind)
        assertEquals("Hash pending pin", pending.kind.label)
        // Nothing reached native and nothing became active before the user said yes.
        assertNull(bridge.selected)
        assertNull(bridge.lastSysmemFlag)
        assertNull(v.state.value.registry.activeId)
        // Never Verified: before, during and after confirmation.
        assertEquals(DriverBadgeKind.PendingPin, DriverBadgeKind.of(v.state.value.registry.find(bundledId)!!))
        v.confirmPendingActivation()
        assertNull(v.state.value.pendingConfirmation)
        assertEquals(bundledId, v.state.value.registry.activeId)
        assertEquals(bundledId, bridge.selected)
        assertEquals(DriverVerifyStatus.Unverified, v.state.value.registry.find(bundledId)!!.status)
        assertEquals(DriverBadgeKind.PendingPin, DriverBadgeKind.of(v.state.value.registry.find(bundledId)!!))
    }

    @Test
    fun cancellingTheConfirmationLeavesEverythingUntouched() {
        val bridge = FakeDriverBridge()
        val v = vm(bridge = bridge)
        v.requestActivate(bundledId)
        v.cancelPendingActivation()
        assertNull(v.state.value.pendingConfirmation)
        assertNull(v.state.value.registry.activeId)
        assertNull(bridge.selected)
        v.confirmPendingActivation() // nothing pending: no-op
        assertNull(bridge.selected)
    }

    @Test
    fun importedUnverifiedDriverAlsoNeedsConfirmation() {
        val bridge = FakeDriverBridge()
        val v = vm(bridge = bridge)
        v.importZip(FakeZip("one".toByteArray()))
        v.requestActivate("user-import-1")
        assertEquals(DriverBadgeKind.Unverified, v.state.value.pendingConfirmation?.kind)
        assertNull(bridge.selected)
    }

    @Test
    fun pinnedVerifiedBundledDriverActivatesWithoutADialog() {
        val bridge = FakeDriverBridge()
        val v = vm(pinnedManifest, bridge)
        v.requestActivate(bundledId)
        assertNull(v.state.value.pendingConfirmation)
        assertEquals(bundledId, v.state.value.registry.activeId)
        assertEquals(DriverBadgeKind.Verified, DriverBadgeKind.of(v.state.value.registry.find(bundledId)!!))
    }

    @Test
    fun mismatchIsBlockedWithoutADialogOrANativeCall() {
        val bridge = FakeDriverBridge()
        val mismatching = object : com.xenia.fold7.nativebridge.DriverBridge by bridge {
            override fun list() = listOf(DriverInfo("bad", "Bad driver", "f".repeat(64), "", DriverVerifyStatus.Mismatch, false))
        }
        val v = DriverManagerViewModel(mismatching, { asset }, InMemoryKeyValueStore(), "/native/lib", Dispatchers.Unconfined)
        v.requestActivate("bad")
        assertNull(v.state.value.pendingConfirmation)
        assertNull(bridge.selected)
        assertNull(v.state.value.registry.activeId)
        assertTrue(v.state.value.message!!.contains("never loaded"))
    }
}
