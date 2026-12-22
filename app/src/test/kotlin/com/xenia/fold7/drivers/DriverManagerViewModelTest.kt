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

    /** The real bundled manifest; the bundled ZIP is only listed when [BundledDriverAssets] provides its bytes. */
    private val asset = DriverTestAssets.realManifest
    private val pinnedBytes = "pinned-turnip-bytes".toByteArray()
    private val pinnedSha = Sha256.hexOf(pinnedBytes)
    private val pinnedManifest = DriverTestAssets.pinnedTo(pinnedSha)

    /** What a user does for an Unverified driver: choose it, then accept the confirmation dialog. */
    private fun DriverManagerViewModel.activateConfirmed(id: String) {
        requestActivate(id)
        if (state.value.pendingConfirmation != null) confirmPendingActivation()
    }

    private fun vm(
        manifestJson: String = asset,
        bridge: FakeDriverBridge = FakeDriverBridge(),
        store: InMemoryKeyValueStore = InMemoryKeyValueStore(),
        bundled: BundledDriverAssets = BundledDriverAssets.None,
    ) = DriverManagerViewModel(bridge, { manifestJson }, store, "/native/lib", Dispatchers.Unconfined, bundled)

    @Test
    fun legacyPendingPinManifestIsRejectedAndListsNoBundledDriver() {
        val legacy = DriverTestAssets.realManifest.replace(DriverTestAssets.REAL_PIN, "PENDING_M0_ARTIFACT_PIN")
        val s = vm(legacy, bundled = FakeBundledAssets(pinnedBytes)).state.value
        assertNotNull("a non-pinned manifest is a manifest error, never an Unverified bundled driver", s.manifestError)
        assertTrue(s.registry.drivers.isEmpty())
    }

    @Test
    fun listsBundledDriverAsVerifiedOnceNativeVerifiedThePackagedBytesAgainstThePin() {
        val bridge = FakeDriverBridge()
        val assets = FakeBundledAssets(pinnedBytes)
        val s = vm(pinnedManifest, bridge, bundled = assets).state.value
        val d = s.registry.drivers.single()
        assertEquals(DriverVerifyStatus.Verified, d.status)
        assertTrue(d.isBundled)
        assertEquals(pinnedSha, d.sha256Hex)
        assertEquals("Mesa Turnip A8xx (v26.0.0-rc08, Vulkan 1.4.335, Adreno 830)", d.displayName)
        assertEquals(DriverBadgeKind.Verified, DriverBadgeKind.of(d))
        assertEquals("native must be asked to verify against the pin", listOf(pinnedSha), bridge.importedExpectedSha)
        assertEquals(1, assets.fdOpens)
    }

    @Test
    fun pinnedBundledDriverIsNeverListedAsVerifiedWithoutThePackagedBytes() {
        val v = vm(pinnedManifest, bundled = BundledDriverAssets.None)
        assertTrue("not packaged: nothing to select, nothing to call Verified", v.state.value.registry.drivers.isEmpty())
        assertTrue(v.state.value.message!!.contains("not packaged"))
    }

    @Test
    fun packagedBytesThatDoNotMatchThePinAreListedAsMismatchAndBlocked() {
        val bridge = FakeDriverBridge()
        val assets = FakeBundledAssets("tampered".toByteArray())
        val v = vm(pinnedManifest, bridge, bundled = assets)
        val d = v.state.value.registry.find(DriverTestAssets.BUNDLED_ID)!!
        assertEquals(DriverVerifyStatus.Mismatch, d.status)
        assertEquals(DriverBadgeKind.Mismatch, DriverBadgeKind.of(d))
        assertEquals("nothing was handed to native", 0, assets.fdOpens)
        assertTrue(bridge.importedExpectedSha.isEmpty())
        v.requestActivate(DriverTestAssets.BUNDLED_ID)
        assertNull(v.state.value.pendingConfirmation)
        assertNull(bridge.selected)
        assertTrue(v.state.value.message!!.contains("never loaded"))
    }

    @Test
    fun nativeRefusingTheBundledImportLeavesItUnlistedWithAReason() {
        val bridge = FakeDriverBridge().apply { nextImportStatus = XeStatus.DRIVER_SHA_MISMATCH }
        val v = vm(pinnedManifest, bridge, bundled = FakeBundledAssets(pinnedBytes))
        assertTrue(v.state.value.registry.drivers.isEmpty())
        assertTrue(v.state.value.message!!.contains("DRIVER_SHA_MISMATCH"))
    }

    @Test
    fun missingNativeLibraryWhileProvisioningIsReportedNotFatal() {
        val bridge = object : com.xenia.fold7.nativebridge.DriverBridge by FakeDriverBridge() {
            override fun importZip(zipFd: Int, expectedSha256: String): DriverImportResult = throw UnsatisfiedLinkError("no .so")
        }
        val v = DriverManagerViewModel(bridge, { pinnedManifest }, InMemoryKeyValueStore(), "/n", Dispatchers.Unconfined, FakeBundledAssets(pinnedBytes))
        assertTrue(v.state.value.registry.drivers.isEmpty())
        assertTrue(v.state.value.message!!.contains("not available"))
    }

    @Test
    fun firstRunMirrorsTheVerifiedBundledDriverAsActiveWithoutLoadingVulkan() {
        val bridge = FakeDriverBridge()
        val v = vm(pinnedManifest, bridge, bundled = FakeBundledAssets(pinnedBytes))
        val id = v.state.value.registry.drivers.single().driverId
        assertEquals(id, v.state.value.registry.activeId)
        assertEquals(id, bridge.selected)
        assertNull("selecting is not loading: no Vulkan on startup", bridge.lastSysmemFlag)
    }

    @Test
    fun importingTheKnownGoodZipByHandPassesThePinAndIsVerified() {
        val bridge = FakeDriverBridge()
        val v = vm(pinnedManifest, bridge)
        v.importZip(FakeZip(pinnedBytes))
        assertEquals(listOf(pinnedSha), bridge.importedExpectedSha)
        assertEquals(DriverVerifyStatus.Verified, v.state.value.registry.drivers.single { !it.driverId.startsWith("turnip") }.status)
    }

    @Test
    fun userImportWithoutAnExpectedDigestIsHandedToNativeUnverified() {
        val bridge = FakeDriverBridge()
        val v = vm(bridge = bridge)
        v.importZip(FakeZip("user-driver".toByteArray()))
        assertEquals(listOf(""), bridge.importedExpectedSha)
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
        assertTrue("no bundled bytes and nothing imported", v.state.value.registry.drivers.isEmpty())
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
        assertTrue(v.state.value.registry.drivers.isEmpty())
    }

    @Test
    fun nativeDigestDisagreementBecomesMismatchAndIsBlocked() {
        val bridge = FakeDriverBridge()
        val custom = object : com.xenia.fold7.nativebridge.DriverBridge by bridge {
            override fun importZip(zipFd: Int, expectedSha256: String) = DriverImportResult(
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
            override fun importZip(zipFd: Int, expectedSha256: String) = DriverImportResult(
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
    fun failedActivationWithoutAKnownGoodDriverSaysWhyAndWhatStaysInUse() {
        val bridge = FakeDriverBridge()
        val v = DriverManagerViewModel(
            bridge, { asset }, InMemoryKeyValueStore(), "/native/lib", Dispatchers.Unconfined,
            lastError = { "driver library exports no vkGetInstanceProcAddr" },
        )
        v.importZip(FakeZip("one".toByteArray()))
        bridge.failingDriverIds += "user-import-1"
        v.activateConfirmed("user-import-1")
        assertNull(v.state.value.registry.activeId)
        val message = v.state.value.message!!
        assertTrue(message, message.contains("driver library exports no vkGetInstanceProcAddr"))
        assertTrue(message, message.contains("the device's own Vulkan driver stays in use"))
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
        val v = vm(pinnedManifest, bridge, bundled = FakeBundledAssets(pinnedBytes))
        val bundledId = v.state.value.registry.drivers.single().driverId
        assertTrue(v.state.value.registry.find(bundledId)!!.isBundled)
        v.importZip(FakeZip("one".toByteArray()))
        val importedId = v.state.value.registry.drivers.single { !it.isBundled }.driverId
        v.delete(bundledId)
        assertEquals(2, v.state.value.registry.drivers.size)
        v.delete(importedId)
        assertEquals(listOf(bundledId), v.state.value.registry.drivers.map { it.driverId })
    }

    // ---- ED lock 3: unverified (user-imported) selection needs confirmation and is never shown as Verified ----

    private val importedId = "user-import-1"

    private fun DriverManagerViewModel.importUnverified() = importZip(FakeZip("one".toByteArray()))

    @Test
    fun selectingAnUnverifiedImportShowsTheConfirmationDialogAndNeverClaimsVerified() {
        val bridge = FakeDriverBridge()
        val v = vm(bridge = bridge)
        v.importUnverified()
        v.requestActivate(importedId)
        val pending = v.state.value.pendingConfirmation
        assertNotNull("confirmation dialog must be requested", pending)
        assertEquals(importedId, pending!!.driverId)
        assertEquals(DriverBadgeKind.Unverified, pending.kind)
        assertEquals("Unverified", pending.kind.label)
        // Nothing reached native and nothing became active before the user said yes.
        assertNull(bridge.selected)
        assertNull(bridge.lastSysmemFlag)
        assertNull(v.state.value.registry.activeId)
        // Never Verified: before, during and after confirmation.
        assertEquals(DriverBadgeKind.Unverified, DriverBadgeKind.of(v.state.value.registry.find(importedId)!!))
        v.confirmPendingActivation()
        assertNull(v.state.value.pendingConfirmation)
        assertEquals(importedId, v.state.value.registry.activeId)
        assertEquals(importedId, bridge.selected)
        assertEquals(DriverVerifyStatus.Unverified, v.state.value.registry.find(importedId)!!.status)
        assertEquals(DriverBadgeKind.Unverified, DriverBadgeKind.of(v.state.value.registry.find(importedId)!!))
    }

    @Test
    fun cancellingTheConfirmationLeavesEverythingUntouched() {
        val bridge = FakeDriverBridge()
        val v = vm(bridge = bridge)
        v.importUnverified()
        v.requestActivate(importedId)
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
        val v = vm(pinnedManifest, bridge, bundled = FakeBundledAssets(pinnedBytes))
        val bundledId = v.state.value.registry.drivers.single().driverId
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
