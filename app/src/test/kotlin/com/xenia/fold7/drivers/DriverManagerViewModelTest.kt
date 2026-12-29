package com.xenia.fold7.drivers

import com.xenia.fold7.core.InMemoryKeyValueStore
import com.xenia.fold7.core.KeyValueStore
import com.xenia.fold7.testutil.CommitRecordingStore
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.test.StandardTestDispatcher
import com.xenia.fold7.nativebridge.DriverImportResult
import com.xenia.fold7.nativebridge.DriverInfo
import com.xenia.fold7.nativebridge.DriverStartup
import com.xenia.fold7.nativebridge.DriverVerifyStatus
import com.xenia.fold7.nativebridge.VulkanDriverProbe
import com.xenia.fold7.nativebridge.XeStatus
import kotlinx.coroutines.flow.MutableStateFlow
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

    /** What `RuntimeLifecycle.start` reports; tests publish outcomes here. */
    private val startup = MutableStateFlow<DriverStartup?>(null)

    private fun vm(
        manifestJson: String = asset,
        bridge: com.xenia.fold7.nativebridge.DriverBridge = FakeDriverBridge(),
        store: KeyValueStore = InMemoryKeyValueStore(),
        bundled: BundledDriverAssets = BundledDriverAssets.None,
        io: CoroutineDispatcher = Dispatchers.Unconfined,
        log: (String) -> Unit = {},
    ) = DriverManagerViewModel(bridge, { manifestJson }, store, io, bundled, driverStartup = startup, log = log)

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
        assertEquals("only the bundled asset goes through the pinned import, with its pin", listOf(pinnedSha), bridge.pinnedImportSha)
        assertTrue("never through the unpinned user import", bridge.importedExpectedSha.isEmpty())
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
        assertTrue(bridge.pinnedImportSha.isEmpty())
        v.requestActivate(DriverTestAssets.BUNDLED_ID)
        assertNull(v.state.value.pendingConfirmation)
        assertNull(bridge.selected)
        assertTrue(v.state.value.message!!.contains("never loaded"))
    }

    @Test
    fun nativeRefusingTheBundledImportLeavesItUnlistedWithAReason() {
        val bridge = FakeDriverBridge().apply { nextImportStatus = XeStatus.DRIVER_SHA_MISMATCH }
        val v = DriverManagerViewModel(
            bridge, { pinnedManifest }, InMemoryKeyValueStore(), Dispatchers.Unconfined, FakeBundledAssets(pinnedBytes),
            lastError = { "pinned import needs the manifest SHA-256" },
        )
        assertTrue(v.state.value.registry.drivers.isEmpty())
        assertEquals(
            "Bundled driver ${DriverTestAssets.BUNDLED_ID} was not accepted by native (DRIVER_SHA_MISMATCH): " +
                "pinned import needs the manifest SHA-256",
            v.state.value.message,
        )
    }

    @Test
    fun aLibraryWithoutThePinnedImportSymbolIsReportedNotFatal() {
        val bridge = object : com.xenia.fold7.nativebridge.DriverBridge by FakeDriverBridge() {
            override fun importPinnedZip(zipFd: Int, pinnedSha256: String): DriverImportResult =
                throw UnsatisfiedLinkError("nativeDriverImportZipPinned")
        }
        val v = DriverManagerViewModel(bridge, { pinnedManifest }, InMemoryKeyValueStore(), Dispatchers.Unconfined, FakeBundledAssets(pinnedBytes))
        assertTrue(v.state.value.registry.drivers.isEmpty())
        assertTrue(v.state.value.message!!.contains("not available"))
    }

    @Test
    fun aUserImportIntoAnExistingIdWithADifferentPackageShowsNativesReason() {
        val bridge = FakeDriverBridge().apply { nextImportStatus = XeStatus.INVALID_ARG }
        val v = DriverManagerViewModel(
            bridge, { asset }, InMemoryKeyValueStore(), Dispatchers.Unconfined,
            lastError = { "driver user-import-1 is already installed from a different package" },
        )
        v.importZip(FakeZip("one".toByteArray(), displayName = "Turnip\u202E.zip"))
        assertEquals(
            "Import rejected (INVALID_ARG) for Turnip.zip: driver user-import-1 is already installed from a different package",
            v.state.value.message,
        )
        assertTrue(v.state.value.registry.drivers.isEmpty())
    }

    @Test
    fun importRejectionsWithoutANativeReasonStillSayWhatHappened() {
        val bridge = FakeDriverBridge().apply { nextImportStatus = XeStatus.INVALID_ARG }
        val v = vm(bridge = bridge)
        v.importZip(FakeZip("one".toByteArray()))
        assertTrue(v.state.value.message!!, v.state.value.message!!.contains("already installed under the same driver id"))
        bridge.nextImportStatus = XeStatus.DRIVER_SHA_MISMATCH
        v.importZip(FakeZip("one".toByteArray()))
        assertTrue(v.state.value.message!!, v.state.value.message!!.contains("does not match the expected SHA-256"))
    }

    @Test
    fun theNewNativeRefusalsShowNativesReason() {
        val reasons = listOf(
            XeStatus.DRIVER_ELF_INVALID to
                "driver library vulkan.ad08xx.so is not an arm64 shared library with 16 KiB aligned, never writable-and-executable " +
                "segments and exactly one non-executable stack (PT_GNU_STACK)",
            XeStatus.DRIVER_ZIP_UNSAFE to "package contains two entries whose names differ only in case or are the same",
            XeStatus.DRIVER_ZIP_UNSAFE to "package has more than one end-of-central-directory record",
        )
        for ((status, reason) in reasons) {
            val bridge = FakeDriverBridge().apply { nextImportStatus = status }
            val v = DriverManagerViewModel(bridge, { asset }, InMemoryKeyValueStore(), Dispatchers.Unconfined, lastError = { reason })
            v.importZip(FakeZip("one".toByteArray()))
            assertEquals("Import rejected (${status.name}) for drv.zip: $reason", v.state.value.message)
            assertTrue(v.state.value.registry.drivers.isEmpty())
        }
    }

    @Test
    fun withoutANativeReasonTheNewRefusalsStillNameTheCause() {
        val bridge = FakeDriverBridge()
        val v = vm(bridge = bridge)
        bridge.nextImportStatus = XeStatus.DRIVER_ELF_INVALID
        v.importZip(FakeZip("one".toByteArray()))
        assertEquals("Import rejected (DRIVER_ELF_INVALID) for drv.zip: ${DriverManagerViewModel.ELF_INVALID_REASON}", v.state.value.message)
        assertTrue(DriverManagerViewModel.ELF_INVALID_REASON.contains("PT_GNU_STACK"))
        bridge.nextImportStatus = XeStatus.DRIVER_ZIP_UNSAFE
        v.importZip(FakeZip("one".toByteArray()))
        assertEquals("Import rejected (DRIVER_ZIP_UNSAFE) for drv.zip: ${DriverManagerViewModel.ZIP_UNSAFE_REASON}", v.state.value.message)
    }

    @Test
    fun aPinnedImportOfAPackageTheAppDoesNotPinShowsThatReason() {
        val bridge = FakeDriverBridge().apply { nextImportStatus = XeStatus.DRIVER_SHA_MISMATCH }
        val withReason = DriverManagerViewModel(
            bridge, { pinnedManifest }, InMemoryKeyValueStore(), Dispatchers.Unconfined, FakeBundledAssets(pinnedBytes),
            lastError = { "the package is not one this app's driver manifest pins" },
        )
        assertEquals(
            "Bundled driver ${DriverTestAssets.BUNDLED_ID} was not accepted by native (DRIVER_SHA_MISMATCH): " +
                "the package is not one this app's driver manifest pins",
            withReason.state.value.message,
        )
        val silent = vm(pinnedManifest, FakeDriverBridge().apply { nextImportStatus = XeStatus.DRIVER_SHA_MISMATCH }, bundled = FakeBundledAssets(pinnedBytes))
        assertEquals(
            "Bundled driver ${DriverTestAssets.BUNDLED_ID} was not accepted by native (DRIVER_SHA_MISMATCH): " +
                DriverManagerViewModel.PINNED_SHA_MISMATCH_REASON,
            silent.state.value.message,
        )
    }

    @Test
    fun importingNeverSelectsTheDriverAndSaysHowToUseIt() {
        val store = InMemoryKeyValueStore()
        val bridge = FakeDriverBridge()
        val v = vm(bridge = bridge, store = store)
        v.importZip(FakeZip("one".toByteArray()))
        assertNull(v.state.value.selectedDriverId)
        assertNull(store.getString(DriverManagerViewModel.KEY_ACTIVE))
        assertNull(bridge.selected)
        assertFalse(v.state.value.restartPromptVisible)
        assertTrue(v.state.value.message!!, v.state.value.message!!.contains("choose Use to select it"))
    }

    @Test
    fun missingNativeLibraryWhileProvisioningIsReportedNotFatal() {
        val bridge = object : com.xenia.fold7.nativebridge.DriverBridge by FakeDriverBridge() {
            override fun importPinnedZip(zipFd: Int, pinnedSha256: String): DriverImportResult = throw UnsatisfiedLinkError("no .so")
        }
        val v = DriverManagerViewModel(bridge, { pinnedManifest }, InMemoryKeyValueStore(), Dispatchers.Unconfined, FakeBundledAssets(pinnedBytes))
        assertTrue(v.state.value.registry.drivers.isEmpty())
        assertTrue(v.state.value.message!!.contains("not available"))
    }

    @Test
    fun firstRunSelectsNothingSoTheDeviceDriverStaysTheDefault() {
        val bridge = FakeDriverBridge()
        val v = vm(pinnedManifest, bridge, bundled = FakeBundledAssets(pinnedBytes))
        assertEquals(1, v.state.value.registry.drivers.size)
        assertNull(v.state.value.registry.activeId)
        assertNull(v.state.value.selectedDriverId)
        assertNull(bridge.selected)
        assertTrue(bridge.openedDriverIds.isEmpty())
        assertFalse(v.state.value.restartPromptVisible)
    }

    @Test
    fun importingTheKnownGoodZipByHandPassesThePinAndIsVerified() {
        val bridge = FakeDriverBridge()
        val v = vm(pinnedManifest, bridge)
        v.importZip(FakeZip(pinnedBytes))
        assertEquals("a user import stays unpinned natively", listOf(pinnedSha), bridge.importedExpectedSha)
        assertTrue(bridge.pinnedImportSha.isEmpty())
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
        val v = DriverManagerViewModel(custom, { asset }, InMemoryKeyValueStore(), Dispatchers.Unconfined)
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
        val v = DriverManagerViewModel(custom, { asset }, InMemoryKeyValueStore(), Dispatchers.Unconfined)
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
    fun choosingADriverStoresItMirrorsItAndPromptsARestartButNeverOpensVulkan() {
        val store = InMemoryKeyValueStore()
        val bridge = FakeDriverBridge()
        val v = vm(bridge = bridge, store = store)
        v.importZip(FakeZip("one".toByteArray()))
        v.activateConfirmed("user-import-1")
        val s = v.state.value
        assertEquals("user-import-1", s.registry.activeId)
        assertEquals("user-import-1", s.selectedDriverId)
        assertEquals("user-import-1", store.getString(DriverManagerViewModel.KEY_ACTIVE))
        assertEquals("user-import-1", bridge.selected)
        assertTrue("a Vulkan loader is chosen once per process", bridge.openedDriverIds.isEmpty())
        assertEquals(0, bridge.probeCalls)
        assertNull(s.sessionDriverId)
        assertTrue(s.needsRestart)
        assertTrue(s.restartPromptVisible)
        // A new view model restores the pointer (listing comes from native, pointers from storage).
        assertEquals("user-import-1", vm(bridge = bridge, store = store).state.value.registry.activeId)
    }

    @Test
    fun dismissingTheRestartPromptKeepsTheChoiceAndTheReminder() {
        val v = vm()
        v.importZip(FakeZip("one".toByteArray()))
        v.activateConfirmed("user-import-1")
        v.dismissRestartPrompt()
        assertFalse(v.state.value.restartPromptVisible)
        assertTrue(v.state.value.needsRestart)
        assertEquals("user-import-1", v.state.value.selectedDriverId)
    }

    @Test
    fun choosingTheDriverAlreadyInUseNeedsNoRestart() {
        val store = InMemoryKeyValueStore().apply { putString(DriverManagerViewModel.KEY_ACTIVE, "user-import-1") }
        val bridge = FakeDriverBridge()
        val v = vm(bridge = bridge, store = store)
        assertEquals("user-import-1", v.state.value.sessionDriverId)
        v.importZip(FakeZip("one".toByteArray()))
        v.selectDeviceDriver()
        assertTrue(v.state.value.restartPromptVisible)
        v.activateConfirmed("user-import-1")
        assertFalse("back to the driver this process started with", v.state.value.needsRestart)
        assertFalse(v.state.value.restartPromptVisible)
    }

    @Test
    fun theDeviceDriverEntryClearsTheSelectionWithoutANativeCallAndPromptsARestart() {
        val store = InMemoryKeyValueStore()
        val bridge = FakeDriverBridge()
        val v = vm(bridge = bridge, store = store)
        v.importZip(FakeZip("one".toByteArray()))
        v.activateConfirmed("user-import-1")
        startup.value = DriverStartup.Loaded("user-import-1", turnip)
        assertFalse(v.state.value.needsRestart)
        bridge.selected = null
        v.selectDeviceDriver()
        assertNull(v.state.value.registry.activeId)
        assertNull(v.state.value.selectedDriverId)
        assertNull(store.getString(DriverManagerViewModel.KEY_ACTIVE))
        assertNull("nothing is selected natively for the device driver", bridge.selected)
        assertTrue(v.state.value.restartPromptVisible)
        assertTrue(bridge.openedDriverIds.isEmpty())
    }

    @Test
    fun theDeviceDriverEntryIsANoOpWhenItIsAlreadySelected() {
        val v = vm()
        v.selectDeviceDriver()
        assertFalse(v.state.value.restartPromptVisible)
        assertFalse(v.state.value.needsRestart)
    }

    private val turnip = VulkanDriverProbe(
        driverId = 18, driverName = "turnip Mesa driver", driverInfo = "Mesa 26.0.0-devel (git-9a720fe0e4)",
        apiVersion = (1L shl 22) or (4L shl 12) or 335L, customLoader = true, customRequested = "user-import-1", matches = true,
    )

    @Test
    fun aLoadedStartShowsTheProbeAsTurnipActiveAndPromotesKnownGood() {
        val store = InMemoryKeyValueStore()
        val v = vm(store = store)
        v.importZip(FakeZip("one".toByteArray()))
        v.activateConfirmed("user-import-1")
        store.putString(
            DriverManagerViewModel.KEY_LAST_PROBE,
            "{\"driver_id\":18,\"driver_name\":\"turnip Mesa driver\",\"driver_info\":\"Mesa 26.0.0-devel (git-9a720fe0e4)\"," +
                "\"api_version\":4211023,\"custom_loader\":true,\"custom_requested\":\"user-import-1\",\"matches\":true}",
        )
        startup.value = DriverStartup.Loaded("user-import-1", turnip)
        val s = v.state.value
        assertEquals("user-import-1", s.sessionDriverId)
        assertFalse(s.needsRestart)
        assertTrue(s.turnipActive)
        assertEquals("turnip Mesa driver", s.probe!!.driverName)
        assertEquals("Mesa 26.0.0-devel (git-9a720fe0e4)", s.probe.driverInfo)
        assertEquals("1.4.335", s.probe.apiVersionText)
        assertNull(s.fallbackMessage)
        assertEquals("user-import-1", s.registry.lastKnownGoodId)
        assertEquals("user-import-1", store.getString(DriverManagerViewModel.KEY_LKG))
    }

    @Test
    fun aFailedStartShowsTheNamedReasonTheDriverFoundAndTheDeviceDriverInUse() {
        val store = InMemoryKeyValueStore()
        val v = vm(store = store)
        v.importZip(FakeZip("one".toByteArray()))
        v.activateConfirmed("user-import-1")
        // What RuntimeLifecycle wrote before publishing the outcome.
        val reason = "driver user-import-1 did not load: the Vulkan driver in use is \"Qualcomm\" (driverID 8), not Turnip"
        store.putString(DriverManagerViewModel.KEY_ACTIVE, null)
        store.putString(DriverManagerViewModel.KEY_LAST_FAILURE, reason)
        store.putString(
            DriverManagerViewModel.KEY_LAST_PROBE,
            "{\"driver_id\":8,\"driver_name\":\"Qualcomm\",\"custom_loader\":true,\"custom_requested\":\"user-import-1\",\"matches\":false,\"error_code\":-11}",
        )
        startup.value = DriverStartup.Failed("user-import-1", XeStatus.DRIVER_LOAD_FAILED, reason, null)
        val s = v.state.value
        assertNull(s.sessionDriverId)
        assertNull(s.registry.activeId)
        assertFalse("rolled back to the device driver: nothing to restart for", s.needsRestart)
        assertFalse("driverID 8 is never Turnip", s.turnipActive)
        assertEquals("Qualcomm", s.probe!!.driverName)
        assertEquals("Driver not loaded ($reason); the device's own Vulkan driver stays in use", s.fallbackMessage)
        assertEquals("user-import-1", s.registry.lastRollback?.fromDriverId)
        assertNull(s.registry.lastRollback?.toDriverId)
    }

    @Test
    fun theCrashGuardReasonIsShownAsIs() {
        val store = InMemoryKeyValueStore()
        val msg = com.xenia.fold7.nativebridge.RuntimeLifecycle.crashGuardMessage("user-import-1")
        val v = vm(store = store)
        store.putString(DriverManagerViewModel.KEY_LAST_FAILURE, msg)
        startup.value = DriverStartup.CrashGuard("user-import-1", msg)
        assertEquals(msg, v.state.value.fallbackMessage)
        assertFalse(v.state.value.turnipActive)
    }

    @Test
    fun sysmemToggleIsPersistedForTheNextStart() {
        val store = InMemoryKeyValueStore()
        val bridge = FakeDriverBridge()
        val v = vm(bridge = bridge, store = store)
        v.importZip(FakeZip("one".toByteArray()))
        assertFalse(v.state.value.registry.sysmemFallback)
        v.setSysmemFallback(true)
        assertTrue(store.getBoolean(DriverManagerViewModel.KEY_SYSMEM, false))
        assertTrue(bridge.openedDriverIds.isEmpty())
        assertTrue(vm(bridge = bridge, store = store).state.value.registry.sysmemFallback)
    }

    @Test
    fun aPackageWithTwoSharedLibrariesIsBlockedBeforeNative() {
        val bridge = FakeDriverBridge()
        val v = vm(bridge = bridge)
        val zip = FakeZip(DriverTestZips.zip("vulkan.ad08xx.so" to DriverTestZips.ELF, "libextra.so" to DriverTestZips.ELF))
        v.importZip(zip)
        assertEquals(0, zip.fdOpens)
        assertTrue(bridge.importedExpectedSha.isEmpty())
        assertTrue(v.state.value.message!!, v.state.value.message!!.contains(DriverVerifier.MULTIPLE_LIBRARIES_REASON))
    }

    @Test
    fun aRefusedDeleteNamesTheRuntimeReason() {
        val bridge = object : com.xenia.fold7.nativebridge.DriverBridge by FakeDriverBridge() {
            override fun delete(driverId: String) = XeStatus.INVALID_ARG
        }
        val v = DriverManagerViewModel(
            bridge, { asset }, InMemoryKeyValueStore(), Dispatchers.Unconfined,
            lastError = { "driver x is loaded in this process; restart the app first" },
        )
        v.delete("x")
        assertTrue(v.state.value.message!!.contains("restart the app first"))
    }

    @Test
    fun manualRollbackSelectsLastKnownGoodNatively() {
        val bridge = FakeDriverBridge()
        val v = vm(bridge = bridge)
        v.importZip(FakeZip("one".toByteArray()))
        v.importZip(FakeZip("two".toByteArray()))
        v.activateConfirmed("user-import-1")
        startup.value = DriverStartup.Loaded("user-import-1", turnip)
        v.select("user-import-2")
        v.rollback()
        assertEquals("user-import-1", v.state.value.registry.activeId)
        assertEquals("user-import-1", bridge.selected)
        assertFalse("rolled back to the driver in use", v.state.value.needsRestart)
        assertTrue(bridge.openedDriverIds.isEmpty())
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
        val v = DriverManagerViewModel(mismatching, { asset }, InMemoryKeyValueStore(), Dispatchers.Unconfined)
        v.requestActivate("bad")
        assertNull(v.state.value.pendingConfirmation)
        assertNull(bridge.selected)
        assertNull(v.state.value.registry.activeId)
        assertTrue(v.state.value.message!!.contains("never loaded"))
    }

    // ---- AppSec H1: only the manifest pin makes a driver Verified ----

    @Test
    fun aTypedDigestThatMatchesIsIntegrityOnlyAndNeverYieldsVerifiedOrSkipsTheDialog() {
        val bridge = FakeDriverBridge()
        val v = vm(bridge = bridge)
        val bytes = "user-driver".toByteArray()
        v.importZip(FakeZip(bytes), expectedSha256 = Sha256.hexOf(bytes))
        assertEquals("the typed digest still reaches native, which blocks a mismatch", listOf(Sha256.hexOf(bytes)), bridge.importedExpectedSha)
        assertEquals("native said Verified for the typed digest", DriverVerifyStatus.Verified, bridge.list().single().status)
        val row = v.state.value.registry.find(importedId)!!
        assertEquals(DriverVerifyStatus.Unverified, row.status)
        v.refresh()
        assertEquals(DriverVerifyStatus.Unverified, v.state.value.registry.find(importedId)!!.status)
        v.requestActivate(importedId)
        assertEquals(DriverBadgeKind.Unverified, v.state.value.pendingConfirmation?.kind)
        assertNull(bridge.selected)
    }

    @Test
    fun aNativeRowVerifiedAgainstADigestOutsideTheManifestIsShownUnverifiedAndConfirmed() {
        val bridge = FakeDriverBridge()
        val listing = object : com.xenia.fold7.nativebridge.DriverBridge by bridge {
            override fun list() = listOf(DriverInfo("typed", "Typed", "a".repeat(64), "", DriverVerifyStatus.Verified, false))
        }
        val v = vm(bridge = listing)
        val row = v.state.value.registry.find("typed")!!
        assertEquals(DriverVerifyStatus.Unverified, row.status)
        assertFalse(row.isBundled)
        v.requestActivate("typed")
        assertEquals(DriverBadgeKind.Unverified, v.state.value.pendingConfirmation?.kind)
    }

    @Test
    fun driverNamesLoseControlAndFormatCharacters() {
        val listing = object : com.xenia.fold7.nativebridge.DriverBridge by FakeDriverBridge() {
            override fun list() = listOf(
                DriverInfo("x", "Safe\u202Edriver\u200B\u0007\n", "b".repeat(64), "", DriverVerifyStatus.Unverified, false),
            )
        }
        assertEquals("Safedriver", vm(bridge = listing).state.value.registry.find("x")!!.displayName)
    }

    @Test
    fun theUnverifiedDialogSaysWhatTheDriverCanReach() {
        assertEquals("It can read and change your game library and save data.", UNVERIFIED_DRIVER_ACCESS_WARNING)
    }

    // ---- M4: deleting the active driver selects the device driver ----

    @Test
    fun deletingTheActiveDriverSelectsTheDeviceDriverNotKnownGood() {
        val store = InMemoryKeyValueStore()
        val v = vm(store = store)
        v.importZip(FakeZip("one".toByteArray()))
        v.importZip(FakeZip("two".toByteArray()))
        v.activateConfirmed("user-import-1")
        startup.value = DriverStartup.Loaded("user-import-1", turnip)
        v.activateConfirmed("user-import-2")
        v.delete("user-import-2")
        val s = v.state.value
        assertNull(s.registry.activeId)
        assertNull(s.selectedDriverId)
        assertNull(store.getString(DriverManagerViewModel.KEY_ACTIVE))
        assertEquals("user-import-1", s.registry.lastKnownGoodId)
        assertEquals("user-import-2 \u2192 device driver (Active driver deleted)", s.registry.lastRollback?.summary)
    }

    // ---- the driver choice is committed off the main thread ----

    @Test
    fun theChoiceIsCommittedOnTheIoDispatcherAndTheRestartWaitsForIt() {
        val store = CommitRecordingStore()
        val io = StandardTestDispatcher(main.dispatcher.scheduler)
        val v = vm(store = store, io = io)
        main.dispatcher.scheduler.advanceUntilIdle()
        v.importZip(FakeZip("one".toByteArray()))
        main.dispatcher.scheduler.advanceUntilIdle()
        v.activateConfirmed("user-import-1")
        assertEquals("user-import-1", v.state.value.selectedDriverId)
        assertTrue("nothing written on the calling thread", store.commits.isEmpty())
        assertTrue(v.state.value.savingSelection)
        assertFalse("no restart before the choice is on disk", v.state.value.restartPromptVisible)
        main.dispatcher.scheduler.advanceUntilIdle()
        assertEquals(listOf(DriverManagerViewModel.KEY_ACTIVE to "user-import-1"), store.commits)
        assertFalse(v.state.value.savingSelection)
        assertTrue(v.state.value.restartPromptVisible)
    }

    @Test
    fun quickSuccessiveChoicesLeaveTheNewestOnDisk() {
        val store = CommitRecordingStore()
        val io = StandardTestDispatcher(main.dispatcher.scheduler)
        val v = vm(store = store, io = io)
        v.importZip(FakeZip("one".toByteArray()))
        main.dispatcher.scheduler.advanceUntilIdle()
        v.activateConfirmed("user-import-1")
        v.selectDeviceDriver()
        main.dispatcher.scheduler.advanceUntilIdle()
        assertNull(store.getString(DriverManagerViewModel.KEY_ACTIVE))
        assertFalse(v.state.value.savingSelection)
    }

    @Test
    fun aFailedCommitIsLoggedAndSurfacedAndOffersNoRestart() {
        val store = CommitRecordingStore().apply { failCommits = true }
        val logged = mutableListOf<String>()
        val v = vm(store = store, log = { logged += it })
        v.importZip(FakeZip("one".toByteArray()))
        v.activateConfirmed("user-import-1")
        assertEquals(DriverManagerViewModel.SAVE_FAILED_MESSAGE, v.state.value.message)
        assertFalse(v.state.value.restartPromptVisible)
        assertFalse(v.state.value.savingSelection)
        assertEquals(1, logged.size)
        assertTrue(logged.single(), logged.single().contains(DriverManagerViewModel.KEY_ACTIVE))
    }

    // ---- AppSec L6 and ALREADY_INITIALIZED ----

    @Test
    fun aRejectedDriverThatWasOpenedPromptsARestartForACleanSession() {
        val v = vm()
        startup.value = DriverStartup.Failed("user-import-1", XeStatus.DRIVER_LOAD_FAILED, "not Turnip", null, driverMapped = true)
        assertTrue(v.state.value.restartPromptVisible)
        assertEquals(RestartReason.RejectedDriverMapped, v.state.value.restartReason)
        v.dismissRestartPrompt()
        assertFalse(v.state.value.restartPromptVisible)
        assertEquals(RestartReason.DriverChange, v.state.value.restartReason)
    }

    @Test
    fun aRefusedOpenDoesNotPromptARestart() {
        val v = vm()
        startup.value = DriverStartup.Failed("user-import-1", XeStatus.DRIVER_LOAD_FAILED, "refused", null)
        assertFalse(v.state.value.restartPromptVisible)
    }

    @Test
    fun aNotVerifiedStartKeepsTheSelectionAndAsksForARestartWithoutARollback() {
        val store = InMemoryKeyValueStore().apply { putString(DriverManagerViewModel.KEY_ACTIVE, "user-import-1") }
        val bridge = FakeDriverBridge()
        val v = vm(bridge = bridge, store = store)
        v.importZip(FakeZip("one".toByteArray()))
        val reason = com.xenia.fold7.nativebridge.RuntimeLifecycle.notVerifiedMessage("user-import-1")
        startup.value = DriverStartup.NotVerified("user-import-1", reason)
        val s = v.state.value
        assertEquals("user-import-1", s.selectedDriverId)
        assertEquals("user-import-1", s.registry.activeId)
        assertNull("not loaded in this process", s.sessionDriverId)
        assertTrue(s.needsRestart)
        assertEquals(reason, s.notVerifiedReason)
        assertNull(s.registry.lastRollback)
        assertNull(s.registry.lastKnownGoodId)
        assertFalse(s.turnipActive)
    }
}
