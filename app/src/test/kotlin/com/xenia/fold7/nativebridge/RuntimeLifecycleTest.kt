package com.xenia.fold7.nativebridge

import com.xenia.fold7.core.InMemoryKeyValueStore
import com.xenia.fold7.drivers.DriverManagerViewModel
import com.xenia.fold7.nativebridge.fake.RecordingNativeRuntimeApi
import com.xenia.fold7.nativebridge.fake.UnlinkedNativeRuntimeApi
import com.xenia.fold7.testutil.CommitRecordingStore
import com.xenia.fold7.testutil.MainDispatcherRule
import kotlinx.coroutines.Dispatchers
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

class RuntimeLifecycleTest {
    @get:Rule val main = MainDispatcherRule()

    private val api = RecordingNativeRuntimeApi()
    private val store = InMemoryKeyValueStore()
    private fun lifecycle(a: NativeRuntimeApi = api) =
        RuntimeLifecycle(NativeRuntimeBridge(a), "/files", "/cache", store, NativeDriverBridge(a, "/files/drivers"), "/native")

    private val turnipProbe = "{\"driver_id\":18,\"driver_name\":\"turnip Mesa driver\",\"driver_info\":\"Mesa 26.0.0-devel (git-9a720fe0e4)\"," +
        "\"driver_version\":0,\"api_version\":4211023,\"vendor_id\":20803,\"device_id\":0,\"device_name\":\"Turnip Adreno (TM) 830\"," +
        "\"custom_loader\":true,\"custom_requested\":\"turnip-a8xx\",\"matches\":true}"
    private val qualcommFallbackProbe = "{\"driver_id\":8,\"driver_name\":\"Qualcomm Technologies Inc. Adreno Vulkan Driver\"," +
        "\"driver_info\":\"Driver Build: x\",\"driver_version\":2155872256,\"api_version\":4206592,\"vendor_id\":20803,\"device_id\":0," +
        "\"device_name\":\"Adreno (TM) 830\",\"custom_loader\":true,\"custom_requested\":\"turnip-a8xx\",\"matches\":false,\"error_code\":-11}"

    private val startOrder = listOf(
        "init(/files,/cache,turnip-a8xx,true)",
        "setThermalMode(false)",
        "setFpsFloor(0)",
        "openVulkanDriver(turnip-a8xx,/native,true)",
        "probeVulkanDriver",
    )

    private fun selectTurnip() {
        store.putString(DriverManagerViewModel.KEY_ACTIVE, "turnip-a8xx")
        store.putBoolean(DriverManagerViewModel.KEY_SYSMEM, true)
    }

    @Test
    fun startInitialisesOnceThenOpensAndProbesTheSelectedDriverBeforeRunning() {
        selectTurnip()
        api.probeJson = turnipProbe
        val l = lifecycle()
        assertEquals(XeStatus.OK, l.start())
        assertEquals(XeStatus.OK, l.start())
        assertEquals(startOrder, api.calls)
        assertTrue(l.running)
        val loaded = l.driverStartup.value as DriverStartup.Loaded
        assertEquals("turnip-a8xx", loaded.driverId)
        assertTrue(loaded.probe.turnipActive)
        assertEquals("turnip Mesa driver (Mesa 26.0.0-devel (git-9a720fe0e4))", loaded.probe.sessionName)
        assertEquals("turnip-a8xx", store.getString(DriverManagerViewModel.KEY_ACTIVE))
        assertNull(store.getString(DriverManagerViewModel.KEY_PENDING))
        assertNull(store.getString(DriverManagerViewModel.KEY_LAST_FAILURE))
        assertEquals(turnipProbe, store.getString(DriverManagerViewModel.KEY_LAST_PROBE))
    }

    @Test
    fun thePendingMarkerIsCommittedBeforeTheDriverIsOpenedAndProbed() {
        val committing = CommitRecordingStore()
        committing.putString(DriverManagerViewModel.KEY_ACTIVE, "turnip-a8xx")
        val seen = mutableListOf<List<Pair<String, String?>>>()
        val watching = object : RecordingNativeRuntimeApi() {
            override fun openVulkanDriver(driverId: String, nativeLibDir: String, enableSysmemFallback: Boolean): XeStatus {
                seen += committing.commits.toList()
                return XeStatus.OK
            }

            override fun probeVulkanDriverJson(): String {
                seen += committing.commits.toList()
                return turnipProbe
            }
        }
        RuntimeLifecycle(NativeRuntimeBridge(watching), "/files", "/cache", committing, NativeDriverBridge(watching, "/d"), "/native").start()
        val pendingCommitted = listOf(DriverManagerViewModel.KEY_PENDING to "turnip-a8xx")
        assertEquals("committed, not just applied, before any driver code runs", listOf(pendingCommitted, pendingCommitted), seen)
        assertNull(committing.getString(DriverManagerViewModel.KEY_PENDING))
    }

    @Test
    fun anOpenThatFindsALoaderAlreadyInUseKeepsTheSelectionAsNotVerified() {
        selectTurnip()
        api.statusFor["openVulkanDriver"] = XeStatus.ALREADY_INITIALIZED
        val l = lifecycle()
        assertEquals(XeStatus.OK, l.start())
        assertTrue(api.calls.none { it == "probeVulkanDriver" })
        assertEquals(
            DriverStartup.NotVerified("turnip-a8xx", RuntimeLifecycle.notVerifiedMessage("turnip-a8xx")),
            l.driverStartup.value,
        )
        assertEquals("the selection is unchanged", "turnip-a8xx", store.getString(DriverManagerViewModel.KEY_ACTIVE))
        assertNull("no crash guard at the next start", store.getString(DriverManagerViewModel.KEY_PENDING))
        assertNull("not a failure", store.getString(DriverManagerViewModel.KEY_LAST_FAILURE))
        assertNull(store.getString(DriverManagerViewModel.KEY_LAST_PROBE))
        assertTrue(l.running)
    }

    @Test
    fun aProbeAnsweringAlreadyInitialisedAlsoKeepsTheSelectionAsNotVerified() {
        selectTurnip()
        api.probeJson = "{\"error_code\":-3}"
        val l = lifecycle()
        l.start()
        assertTrue(l.driverStartup.value is DriverStartup.NotVerified)
        assertEquals("turnip-a8xx", store.getString(DriverManagerViewModel.KEY_ACTIVE))
        assertNull(store.getString(DriverManagerViewModel.KEY_PENDING))
        assertNull(store.getString(DriverManagerViewModel.KEY_LAST_FAILURE))
    }

    @Test
    fun aFailureAfterASuccessfulOpenSaysTheDriverIsStillMapped() {
        selectTurnip()
        api.probeJson = qualcommFallbackProbe
        val l = lifecycle()
        l.start()
        assertTrue((l.driverStartup.value as DriverStartup.Failed).driverMapped)
    }

    @Test
    fun aLibraryChangedOnDiskAfterTheCheckIsAFailureNamedByTheRuntime() {
        selectTurnip()
        api.probeJson = "{\"error_code\":-11}"
        api.lastErrorText = "driver turnip-a8xx did not load: its library changed on disk after it was checked"
        val l = lifecycle()
        l.start()
        val failed = l.driverStartup.value as DriverStartup.Failed
        assertEquals(XeStatus.DRIVER_LOAD_FAILED, failed.status)
        assertEquals("driver turnip-a8xx did not load: its library changed on disk after it was checked", failed.reason)
        assertTrue("opened, then rejected: a restart is offered", failed.driverMapped)
        assertNull(store.getString(DriverManagerViewModel.KEY_ACTIVE))
        assertEquals(failed.reason, store.getString(DriverManagerViewModel.KEY_LAST_FAILURE))
    }

    @Test
    fun aRefusedOpenMapsNothing() {
        selectTurnip()
        api.statusFor["openVulkanDriver"] = XeStatus.DRIVER_LOAD_FAILED
        val l = lifecycle()
        l.start()
        assertFalse((l.driverStartup.value as DriverStartup.Failed).driverMapped)
    }

    @Test
    fun crashGuardSkipsTheOpenWhenThePreviousStartWithTheSameDriverNeverFinished() {
        selectTurnip()
        store.putString(DriverManagerViewModel.KEY_PENDING, "turnip-a8xx")
        val l = lifecycle()
        assertEquals(XeStatus.OK, l.start())
        assertEquals("init gets the device driver; nothing is opened or probed", listOf("init(/files,/cache,,true)", "setThermalMode(false)", "setFpsFloor(0)"), api.calls)
        assertNull(store.getString(DriverManagerViewModel.KEY_ACTIVE))
        assertNull(store.getString(DriverManagerViewModel.KEY_PENDING))
        assertEquals(
            "The app stopped while starting driver turnip-a8xx; the device's own driver is in use.",
            store.getString(DriverManagerViewModel.KEY_LAST_FAILURE),
        )
        assertEquals(DriverStartup.CrashGuard("turnip-a8xx", RuntimeLifecycle.crashGuardMessage("turnip-a8xx")), l.driverStartup.value)
        assertTrue(l.running)
    }

    @Test
    fun aStalePendingMarkerForAnotherDriverIsNotACrash() {
        selectTurnip()
        store.putString(DriverManagerViewModel.KEY_PENDING, "older-driver")
        api.probeJson = turnipProbe
        lifecycle().start()
        assertEquals(startOrder, api.calls)
    }

    @Test
    fun aRefusedOpenRollsBackToTheDeviceDriverWithTheRuntimeReasonAndSkipsTheProbe() {
        selectTurnip()
        api.statusFor["openVulkanDriver"] = XeStatus.DRIVER_LOAD_FAILED
        api.lastErrorText = "custom drivers are turned off by debug.xf7.custom_driver=0"
        val l = lifecycle()
        l.start()
        assertTrue(api.calls.none { it == "probeVulkanDriver" })
        val failed = l.driverStartup.value as DriverStartup.Failed
        assertEquals(XeStatus.DRIVER_LOAD_FAILED, failed.status)
        assertNull(failed.probe)
        assertNull(store.getString(DriverManagerViewModel.KEY_ACTIVE))
        assertNull(store.getString(DriverManagerViewModel.KEY_PENDING))
        assertEquals("custom drivers are turned off by debug.xf7.custom_driver=0", store.getString(DriverManagerViewModel.KEY_LAST_FAILURE))
        assertNull(store.getString(DriverManagerViewModel.KEY_LAST_PROBE))
        assertTrue("the runtime still starts on the device driver", l.running)
    }

    @Test
    fun aProbeThatFindsTheStockDriverIsAFailureThatKeepsWhatWasFound() {
        selectTurnip()
        api.probeJson = qualcommFallbackProbe
        api.lastErrorText = "driver turnip-a8xx did not load: the Vulkan driver in use is \"Qualcomm\" (driverID 8), not Turnip"
        val l = lifecycle()
        l.start()
        val failed = l.driverStartup.value as DriverStartup.Failed
        assertEquals(XeStatus.DRIVER_LOAD_FAILED, failed.status)
        assertEquals(8L, failed.probe!!.driverId)
        assertFalse(failed.probe.turnipActive)
        assertNull(store.getString(DriverManagerViewModel.KEY_ACTIVE))
        assertTrue(store.getString(DriverManagerViewModel.KEY_LAST_FAILURE)!!.contains("not Turnip"))
        assertEquals(qualcommFallbackProbe, store.getString(DriverManagerViewModel.KEY_LAST_PROBE))
    }

    @Test
    fun theStubHostProbeIsAFailureNamedByItsStatusWhenTheRuntimeGaveNoReason() {
        selectTurnip()
        val l = lifecycle() // probe default: {"error_code":-18}
        l.start()
        val failed = l.driverStartup.value as DriverStartup.Failed
        assertEquals(XeStatus.CORE_NOT_LINKED, failed.status)
        assertTrue(failed.reason, failed.reason.contains("CORE_NOT_LINKED"))
        assertNull(store.getString(DriverManagerViewModel.KEY_ACTIVE))
        assertNull("a bare error code reports no driver", store.getString(DriverManagerViewModel.KEY_LAST_PROBE))
    }

    @Test
    fun anOkProbeThatIsNotTurnipIsStillRefused() {
        selectTurnip()
        api.probeJson = qualcommFallbackProbe.replace(",\"error_code\":-11", "")
        val l = lifecycle()
        l.start()
        val failed = l.driverStartup.value as DriverStartup.Failed
        assertTrue(failed.reason, failed.reason.contains("not Turnip"))
        assertNull(store.getString(DriverManagerViewModel.KEY_ACTIVE))
    }

    @Test
    fun malformedProbeJsonIsAFailure() {
        selectTurnip()
        api.probeJson = "not json"
        val l = lifecycle()
        l.start()
        assertEquals(XeStatus.INTERNAL_ERROR, (l.driverStartup.value as DriverStartup.Failed).status)
        assertNull(store.getString(DriverManagerViewModel.KEY_ACTIVE))
    }

    @Test
    fun aLibraryWithoutTheProbeSymbolDegradesToTheDeviceDriver() {
        selectTurnip()
        val old = object : RecordingNativeRuntimeApi() {
            override fun probeVulkanDriverJson(): String = throw UnsatisfiedLinkError("nativeVulkanProbeDriver")

            override fun setFpsFloor(fps: Int): XeStatus = throw UnsatisfiedLinkError("nativeRtSetFpsFloor")
        }
        val l = lifecycle(old)
        assertEquals(XeStatus.OK, l.start())
        assertTrue(l.running)
        assertEquals(XeStatus.UNSUPPORTED_PLATFORM_API, (l.driverStartup.value as DriverStartup.Failed).status)
        assertNull(store.getString(DriverManagerViewModel.KEY_ACTIVE))
        assertNull(store.getString(DriverManagerViewModel.KEY_PENDING))
    }

    @Test
    fun withoutACustomDriverNothingIsOpenedOrProbedAndOldResultsAreCleared() {
        store.putString(DriverManagerViewModel.KEY_LAST_PROBE, "{\"driver_id\":18,\"driver_name\":\"old\"}")
        store.putString(DriverManagerViewModel.KEY_LAST_FAILURE, "old failure")
        val l = lifecycle()
        l.start()
        assertEquals(listOf("init(/files,/cache,,false)", "setThermalMode(false)", "setFpsFloor(0)"), api.calls)
        assertEquals(DriverStartup.DeviceDriver, l.driverStartup.value)
        assertNull(store.getString(DriverManagerViewModel.KEY_LAST_PROBE))
        assertNull(store.getString(DriverManagerViewModel.KEY_LAST_FAILURE))
    }

    @Test
    fun theDriverIsOpenedOncePerProcessEvenAcrossAStopAndStart() {
        selectTurnip()
        api.probeJson = turnipProbe
        val l = lifecycle()
        l.start()
        l.stop()
        l.start()
        assertEquals(1, api.calls.count { it.startsWith("openVulkanDriver") })
        assertEquals(1, api.calls.count { it == "probeVulkanDriver" })
    }

    @Test
    fun theStoredThermalModeIsAppliedAfterInit() {
        store.putBoolean(com.xenia.fold7.thermal.ThermalViewModel.KEY_THERMAL_MODE, true)
        lifecycle().start()
        assertEquals(listOf("init(/files,/cache,,false)", "setThermalMode(true)", "setFpsFloor(0)"), api.calls)
    }

    @Test
    fun theStoredSustained30IsAppliedAsAFloorOf30RightAfterThermalMode() {
        store.putBoolean(com.xenia.fold7.thermal.ThermalViewModel.KEY_SUSTAINED_30, true)
        lifecycle().start()
        assertEquals(listOf("init(/files,/cache,,false)", "setThermalMode(false)", "setFpsFloor(30)"), api.calls)
    }

    @Test
    fun aFailedInitDoesNotTouchThermalModeTheFloorOrTheDriver() {
        selectTurnip()
        api.statusFor["init"] = XeStatus.INTERNAL_ERROR
        val l = lifecycle()
        l.start()
        assertEquals(listOf("init(/files,/cache,turnip-a8xx,true)"), api.calls)
        assertNull(l.driverStartup.value)
        assertEquals("turnip-a8xx", store.getString(DriverManagerViewModel.KEY_ACTIVE))
    }

    @Test
    fun alreadyInitialisedCountsAsRunning() {
        api.statusFor["init"] = XeStatus.ALREADY_INITIALIZED
        val l = lifecycle()
        l.start()
        assertTrue(l.running)
        assertEquals(XeStatus.ALREADY_INITIALIZED, l.lastStatus)
    }

    @Test
    fun failedInitIsNotRunningAndIsRetriedOnNextStart() {
        api.statusFor["init"] = XeStatus.IO_ERROR
        val l = lifecycle()
        assertEquals(XeStatus.IO_ERROR, l.start())
        assertFalse(l.running)
        api.statusFor.remove("init")
        assertEquals(XeStatus.OK, l.start())
        assertTrue(l.running)
        assertEquals(2, api.calls.count { it.startsWith("init") })
    }

    @Test
    fun stopHaltsTheTitleThenShutsDownAndIsANoOpWhenNotRunning() {
        val l = lifecycle()
        assertEquals(XeStatus.OK, l.stop())
        assertTrue(api.calls.isEmpty())
        l.start()
        api.calls.clear()
        l.stop()
        assertEquals(listOf("stopTitle", "shutdown"), api.calls)
        assertFalse(l.running)
    }

    @Test
    fun stopRecordsThatTheProcessMustRestartWhenTheTitleCouldNotBeTornDown() {
        val l = lifecycle()
        l.start()
        api.statusFor["stopTitle"] = XeStatus.RESTART_REQUIRED
        l.stop()
        assertEquals(listOf("stopTitle", "shutdown"), api.calls.takeLast(2))
        assertTrue(l.restartRequired)
        assertFalse(l.running)
    }

    @Test
    fun aCleanStopDoesNotAskForARestart() {
        val l = lifecycle()
        l.start()
        l.stop()
        assertFalse(l.restartRequired)
    }

    @Test
    fun missingLibraryNeverCrashesTheLifecycle() {
        val throwing = object : RecordingNativeRuntimeApi() {
            override fun init(appPrivateDir: String, cacheDir: String, activeDriverId: String, tuDebugSysmem: Boolean): XeStatus =
                throw UnsatisfiedLinkError("no .so")
        }
        val l = lifecycle(throwing)
        assertEquals(XeStatus.UNSUPPORTED_PLATFORM_API, l.start())
        assertFalse(l.running)
        assertEquals(XeStatus.OK, l.stop())
    }

    // ---- diagnostics view model ----
    private fun diag(lifecycle: RuntimeLifecycle?, bridges: NativeBridges?, path: String = "/diag/x.zip") = NativeDiagnosticsViewModel(
        NativeRuntimeProbe { api },
        Dispatchers.Unconfined,
        lifecycle,
        bridges,
        { path },
    )

    @Test
    fun diagnosticsShowRuntimeStateAndAdpfFromTheLatestNativeSlot() {
        val l = lifecycle().also { it.start() }
        api.hudJson = "{\"frame_index\":12,\"fps\":29.9,\"frame_time_us\":33400,\"thermal_tier\":1,\"adpf_target_fps\":30,\"dropped_records\":0}"
        val vm = diag(l, NativeBridgesFactory.real(api, "/d"))
        val live = vm.live.value
        assertEquals("Runtime: initialised", live.runtimeState)
        assertEquals("ADPF: target 30 FPS, thermal tier T1 (latest native slot)", live.adpf)
        assertTrue("AAudio is reported as not exposed, not guessed", live.audio.contains("not exposed"))
        assertTrue(vm.state.value is NativeRuntimeDiagnostics.Linked)
    }

    @Test
    fun diagnosticsWithoutNativeSayStandInsAndNeverInventAdpf() {
        val vm = diag(null, null)
        assertTrue(vm.live.value.runtimeState.contains("stand-ins"))
        assertTrue(vm.live.value.adpf.contains("no frames"))
    }

    @Test
    fun failedInitIsShownWithItsStatusName() {
        api.statusFor["init"] = XeStatus.IO_ERROR
        val l = lifecycle().also { it.start() }
        assertEquals("Runtime: init failed (IO_ERROR)", diag(l, null).live.value.runtimeState)
    }

    @Test
    fun exportDiagnosticsWritesThroughNativeAndReportsThePath() {
        val b = NativeBridgesFactory.real(api, "/d")
        val vm = diag(lifecycle().also { it.start() }, b)
        vm.exportDiagnostics()
        assertTrue(api.calls.contains("exportDiagnosticZip(/diag/x.zip)"))
        assertEquals("Diagnostics saved to /diag/x.zip", vm.live.value.lastExport)
        api.statusFor["exportDiagnosticZip"] = XeStatus.IO_ERROR
        vm.exportDiagnostics()
        assertEquals("Export failed (IO_ERROR)", vm.live.value.lastExport)
    }

    @Test
    fun exportWithoutNativeOrLocationSaysWhy() {
        assertTrue(diag(null, null).also { it.exportDiagnostics() }.live.value.lastExport!!.contains("no native runtime"))
        val vm = diag(null, NativeBridgesFactory.real(api, "/d"), path = "")
        vm.exportDiagnostics()
        assertTrue(vm.live.value.lastExport!!.contains("no writable location"))
        assertNotNull(vm.live.value.lastExport)
    }
}
