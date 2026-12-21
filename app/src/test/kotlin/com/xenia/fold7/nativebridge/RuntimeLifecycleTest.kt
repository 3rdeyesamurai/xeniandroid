package com.xenia.fold7.nativebridge

import com.xenia.fold7.core.InMemoryKeyValueStore
import com.xenia.fold7.drivers.DriverManagerViewModel
import com.xenia.fold7.nativebridge.fake.RecordingNativeRuntimeApi
import com.xenia.fold7.nativebridge.fake.UnlinkedNativeRuntimeApi
import com.xenia.fold7.testutil.MainDispatcherRule
import kotlinx.coroutines.Dispatchers
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

class RuntimeLifecycleTest {
    @get:Rule val main = MainDispatcherRule()

    private val api = RecordingNativeRuntimeApi()
    private val store = InMemoryKeyValueStore()
    private fun lifecycle(a: NativeRuntimeApi = api) = RuntimeLifecycle(NativeRuntimeBridge(a), "/files", "/cache", store)

    @Test
    fun startInitialisesOnceWithPersistedDriverAndSysmemChoice() {
        store.putString(DriverManagerViewModel.KEY_ACTIVE, "user-turnip-abc")
        store.putBoolean(DriverManagerViewModel.KEY_SYSMEM, true)
        val l = lifecycle()
        assertEquals(XeStatus.OK, l.start())
        assertEquals(XeStatus.OK, l.start())
        assertEquals(listOf("init(/files,/cache,user-turnip-abc,true)", "setThermalMode(false)"), api.calls)
        assertTrue(l.running)
    }

    @Test
    fun theStoredThermalModeIsAppliedAfterInit() {
        store.putBoolean(com.xenia.fold7.thermal.ThermalViewModel.KEY_THERMAL_MODE, true)
        lifecycle().start()
        assertEquals(listOf("init(/files,/cache,,false)", "setThermalMode(true)"), api.calls)
    }

    @Test
    fun aFailedInitDoesNotTouchThermalMode() {
        api.statusFor["init"] = XeStatus.INTERNAL_ERROR
        lifecycle().start()
        assertEquals(listOf("init(/files,/cache,,false)"), api.calls)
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
