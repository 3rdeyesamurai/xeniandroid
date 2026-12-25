package com.xenia.fold7.nativebridge

import com.xenia.fold7.input.ControllerMapping
import com.xenia.fold7.input.DeadzoneConfig
import com.xenia.fold7.input.InputConfig
import com.xenia.fold7.input.XInputButton
import com.xenia.fold7.nativebridge.fake.RecordingNativeRuntimeApi
import com.xenia.fold7.nativebridge.fake.UnlinkedNativeRuntimeApi
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/** The real adapters over [NativeRuntimeApi], driven by a recording api: no device, no .so. */
class RealNativeBridgesTest {
    private val api = RecordingNativeRuntimeApi()
    private val REAL = "27e400a39cae06ac22695d74b837449868f712c679662c5793776bd575eca3bd"

    // ---- saf_vfs ----
    @Test
    fun safRegisterPassesFdSizeAndKeyThroughAndReturnsNativeStatus() {
        val bridge = NativeSafVfsBridge(api)
        assertEquals(XeStatus.OK, bridge.registerFd("content://doc/1", 42, 1234L))
        api.statusFor["registerSafFd"] = XeStatus.PERMISSION_DENIED
        assertEquals(XeStatus.PERMISSION_DENIED, bridge.registerFd("content://doc/2", 43, 5L))
        assertEquals(XeStatus.OK, bridge.unregisterFd("content://doc/1"))
        api.safHandle = 9L
        assertEquals(9L, bridge.resolveHandle("content://doc/1"))
        assertEquals(
            listOf(
                "registerSafFd(content://doc/1,42,1234)",
                "registerSafFd(content://doc/2,43,5)",
                "unregisterSafFd(content://doc/1)",
                "resolveSafHandle(content://doc/1)",
            ),
            api.calls,
        )
    }

    @Test
    fun linkErrorsPropagateSoTheFdHandoffCanCloseTheFd() {
        val bridge = NativeSafVfsBridge(object : RecordingNativeRuntimeApi() {
            override fun registerSafFd(uriKey: String, detachedFd: Int, sizeBytes: Long): XeStatus = throw UnsatisfiedLinkError("x")
        })
        assertThrows(UnsatisfiedLinkError::class.java) { bridge.registerFd("k", 1, 1) }
    }

    // ---- lifecycle ----
    @Test
    fun runtimeBridgeMapsEveryLifecycleCall() {
        val rt = NativeRuntimeBridge(api)
        assertEquals(XeStatus.OK, rt.init("/data/app", "/cache", "drv", true))
        assertEquals(XeStatus.OK, rt.launchTitle("uri", "[x]"))
        assertEquals(XeStatus.OK, rt.setThermalMode(true))
        assertEquals(XeStatus.OK, rt.exportDiagnosticZip("/out.zip"))
        assertEquals(XeStatus.OK, rt.stopTitle())
        assertEquals(XeStatus.OK, rt.shutdown())
        assertEquals(
            listOf(
                "init(/data/app,/cache,drv,true)",
                "launchTitle(uri,[x])",
                "setThermalMode(true)",
                "exportDiagnosticZip(/out.zip)",
                "stopTitle",
                "shutdown",
            ),
            api.calls,
        )
    }

    @Test
    fun surfaceUpdateSendsPostureCodeFlexFlagAndNeverRotates() {
        val rt = NativeRuntimeBridge(api)
        rt.updateSurface(SurfaceUpdate(2184, 1968, FoldPosture.HalfOpenedFlex, true))
        rt.updateSurface(SurfaceUpdate(1080, 2520, FoldPosture.Cover, false))
        // surface=false means a null Surface (detach); width/height are passed unchanged.
        assertEquals(listOf("updateSurface(false,2184,1968,2,true)", "updateSurface(false,1080,2520,0,false)"), api.calls)
    }

    @Test
    fun thermalModeBeforeInitReportsNativeNotInitialized() {
        api.statusFor["setThermalMode"] = XeStatus.NOT_INITIALIZED
        assertEquals(XeStatus.NOT_INITIALIZED, NativeRuntimeBridge(api).setThermalMode(true))
    }

    @Test
    fun fpsFloorPassesTheValueThroughAndReturnsTheNativeStatus() {
        val rt = NativeRuntimeBridge(api)
        assertEquals(XeStatus.OK, rt.setFpsFloor(30))
        api.statusFor["setFpsFloor"] = XeStatus.INVALID_ARG
        assertEquals(XeStatus.INVALID_ARG, rt.setFpsFloor(25))
        assertEquals(listOf("setFpsFloor(30)", "setFpsFloor(25)"), api.calls)
    }

    // ---- Vulkan driver probe ----
    @Test
    fun probeJsonPassesThroughUnchanged() {
        api.probeJson = "{\"driver_id\":18,\"driver_name\":\"turnip Mesa driver\"}"
        assertEquals(api.probeJson, NativeDriverBridge(api, "/r").probeVulkanDriverJson())
        assertEquals(listOf("probeVulkanDriver"), api.calls)
    }

    @Test
    fun probeParsesEveryContractFieldIncludingUint32ValuesAboveIntMax() {
        val p = VulkanDriverProbe.parse(
            "{\"driver_id\":18,\"driver_name\":\"turnip Mesa driver\",\"driver_info\":\"Mesa 26.0.0-devel (git-9a720fe0e4)\"," +
                "\"driver_version\":4294967295,\"api_version\":4211023,\"vendor_id\":20803,\"device_id\":1124073472," +
                "\"device_name\":\"Turnip Adreno (TM) 830\",\"custom_loader\":true,\"custom_requested\":\"turnip-a8xx-pinned\",\"matches\":true}",
        )!!
        assertEquals(18L, p.driverId)
        assertEquals(4294967295L, p.driverVersion)
        assertEquals(20803L, p.vendorId)
        assertEquals("Turnip Adreno (TM) 830", p.deviceName)
        assertEquals("turnip-a8xx-pinned", p.customRequested)
        assertEquals("1.4.335", p.apiVersionText)
        assertEquals(XeStatus.OK, p.status)
        assertTrue(p.turnipActive)
        assertTrue(p.reportsDriver)
        assertEquals("turnip Mesa driver (Mesa 26.0.0-devel (git-9a720fe0e4))", p.sessionName)
    }

    @Test
    fun turnipIsActiveOnlyForDriverId18WithoutAnError() {
        assertFalse(VulkanDriverProbe.parse("{\"driver_id\":8,\"driver_name\":\"Qualcomm\",\"custom_requested\":null}")!!.turnipActive)
        val failed = VulkanDriverProbe.parse("{\"driver_id\":18,\"driver_name\":\"turnip Mesa driver\",\"error_code\":-11}")!!
        assertFalse(failed.turnipActive)
        assertEquals(XeStatus.DRIVER_LOAD_FAILED, failed.status)
        assertNull(VulkanDriverProbe.parse("{\"driver_id\":8,\"driver_name\":\"Qualcomm\",\"custom_requested\":null}")!!.customRequested)
    }

    @Test
    fun aBareErrorCodeIsAProbeWithoutADriverAndGarbageIsNull() {
        val stub = VulkanDriverProbe.parse("{\"error_code\":-18}")!!
        assertEquals(XeStatus.CORE_NOT_LINKED, stub.status)
        assertFalse(stub.reportsDriver)
        assertFalse(stub.turnipActive)
        for (bad in listOf("", "zzz", "{}", "[]", "{\"driver_id\":\"x\"}")) assertNull(bad, VulkanDriverProbe.parse(bad))
    }

    // ---- turnip_loader ----
    private val verifiedRow = "{\"driver_id\":\"user-turnip-27e400a39cae\",\"display_name\":\"Turnip A8XX Draft (Vulkan 1.4.335)\"," +
        "\"sha256\":\"27e400a39cae06ac22695d74b837449868f712c679662c5793776bd575eca3bd\",\"mesa_commit\":\"\",\"library\":\"vulkan.ad08xx.so\",\"status\":\"verified\",\"bundled\":false,\"active\":true}"

    @Test
    fun listParsesNativeRowsAndMapsStatusStrings() {
        api.listJson = "[" + verifiedRow + "," +
            "{\"driver_id\":\"b\",\"display_name\":\"B\",\"sha256\":\"" + "b".repeat(64) + "\",\"mesa_commit\":\"m\",\"library\":\"l\",\"status\":\"unverified\",\"bundled\":false,\"active\":false}," +
            "{\"driver_id\":\"c\",\"status\":\"mismatch\"}," +
            "{\"driver_id\":\"d\",\"status\":\"???\"}," +
            "{\"display_name\":\"no id\"}]"
        val rows = NativeDriverBridge(api, "/root").list()
        assertEquals(listOf("user-turnip-27e400a39cae", "b", "c", "d"), rows.map { it.driverId })
        assertEquals(
            listOf(DriverVerifyStatus.Verified, DriverVerifyStatus.Unverified, DriverVerifyStatus.Mismatch, DriverVerifyStatus.Mismatch),
            rows.map { it.status },
        )
        assertEquals("Turnip A8XX Draft (Vulkan 1.4.335)", rows[0].displayName)
        assertEquals("c", rows[2].displayName) // no display name: fall back to the id
        assertEquals(REAL, rows[0].sha256Hex)
    }

    @Test
    fun malformedListJsonIsAnEmptyListNotACrash() {
        for (bad in listOf("", "not json", "{}", "[1,2]")) {
            api.listJson = bad
            assertTrue(bad, NativeDriverBridge(api, "/root").list().isEmpty())
        }
    }

    @Test
    fun importPassesFdLowercasedExpectedShaAndExtractRootAndMergesTheRegistryRow() {
        api.importJson = "{\"driver_id\":\"user-turnip-27e400a39cae\",\"sha256\":\"27e400a39cae06ac22695d74b837449868f712c679662c5793776bd575eca3bd\",\"library\":\"vulkan.ad08xx.so\",\"status\":\"verified\"}"
        api.listJson = "[" + verifiedRow + "]"
        val result = NativeDriverBridge(api, "/data/files/drivers").importZip(99, "  " + REAL.uppercase() + " ")
        assertEquals(XeStatus.OK, result.status)
        val info = result.info!!
        assertEquals(DriverVerifyStatus.Verified, info.status)
        assertEquals("Turnip A8XX Draft (Vulkan 1.4.335)", info.displayName)
        assertFalse(info.isBundled)
        assertEquals("driverImportZip(99,$REAL,/data/files/drivers)", api.calls.first())
    }

    @Test
    fun emptyExpectedShaMeansUnverifiedUserImport() {
        api.importJson = "{\"driver_id\":\"user-turnip-aaaaaaaaaaaa\",\"sha256\":\"" + "a".repeat(64) + "\",\"library\":\"l\",\"status\":\"unverified\"}"
        val r = NativeDriverBridge(api, "/r").importZip(5, "")
        assertEquals(DriverVerifyStatus.Unverified, r.info!!.status)
        assertEquals("driverImportZip(5,,/r)", api.calls.first())
        assertEquals("no registry row: fall back to the id", "user-turnip-aaaaaaaaaaaa", r.info.displayName)
    }

    @Test
    fun thePinnedImportCallsThePinnedJniWithPinnedTrueAndParsesTheSameJson() {
        api.importJson = "{\"driver_id\":\"turnip-a8xx-v26.0.0-rc08\",\"sha256\":\"$REAL\",\"library\":\"vulkan.ad08xx.so\",\"status\":\"verified\"}"
        val r = NativeDriverBridge(api, "/r").importPinnedZip(7, " " + REAL.uppercase())
        assertEquals(XeStatus.OK, r.status)
        assertEquals(DriverVerifyStatus.Verified, r.info!!.status)
        assertEquals("driverImportZipPinned(7,$REAL,/r,true)", api.calls.first())
        api.importJson = "{\"error_code\":-8}"
        assertEquals(XeStatus.DRIVER_SHA_MISMATCH, NativeDriverBridge(api, "/r").importPinnedZip(7, "").status)
    }

    @Test
    fun theUserImportNeverUsesThePinnedJni() {
        api.importJson = "{\"error_code\":-1}"
        assertEquals(XeStatus.INVALID_ARG, NativeDriverBridge(api, "/r").importZip(5, "").status)
        assertTrue(api.calls.none { it.startsWith("driverImportZipPinned") })
    }

    @Test
    fun nativeShaMismatchErrorCodeBecomesStatusAndNoInfo() {
        api.importJson = "{\"error_code\":-8}"
        val r = NativeDriverBridge(api, "/r").importZip(5, "c".repeat(64))
        assertEquals(XeStatus.DRIVER_SHA_MISMATCH, r.status)
        assertNull(r.info)
        api.importJson = "{\"error_code\":-9}"
        assertEquals(XeStatus.DRIVER_ZIP_UNSAFE, NativeDriverBridge(api, "/r").importZip(5, "").status)
    }

    @Test
    fun garbageImportJsonIsInternalError() {
        for (bad in listOf("", "zzz", "{}", "{\"driver_id\":1}")) {
            api.importJson = bad
            val r = NativeDriverBridge(api, "/r").importZip(5, "")
            assertEquals(bad, XeStatus.INTERNAL_ERROR, r.status)
            assertNull(r.info)
        }
    }

    @Test
    fun selectDeleteAndOpenVulkanPassThrough() {
        val d = NativeDriverBridge(api, "/r")
        assertEquals(XeStatus.OK, d.selectActive("x"))
        assertEquals(XeStatus.OK, d.delete("x"))
        api.statusFor["openVulkanDriver"] = XeStatus.DRIVER_LOAD_FAILED
        assertEquals(XeStatus.DRIVER_LOAD_FAILED, d.openVulkan("x", "/native", true))
        assertEquals(listOf("driverSelect(x)", "driverDelete(x)", "openVulkanDriver(x,/native,true)"), api.calls)
    }

    // ---- telemetry ----
    @Test
    fun hudSnapshotPassesRealJsonAndTreatsTheJniFailureStubAsAnError() {
        api.hudJson = "{\"frame_index\":5}"
        val ok = NativeTelemetryBridge(api).snapshotHud()
        assertEquals(XeStatus.OK, ok.status)
        assertEquals("{\"frame_index\":5}", ok.json)
        api.hudJson = "{}"
        val failed = NativeTelemetryBridge(api).snapshotHud()
        assertFalse(failed.status == XeStatus.OK)
        assertNull(failed.json)
    }

    @Test
    fun telemetryExportMapsFormatBytes() {
        val t = NativeTelemetryBridge(api)
        t.export("/a.json", TelemetryExportFormat.Json)
        t.export("/a.csv", TelemetryExportFormat.Csv)
        assertEquals(listOf("exportTelemetry(/a.json,0)", "exportTelemetry(/a.csv,1)"), api.calls)
    }

    // ---- input ----
    private fun config(mapping: ControllerMapping = ControllerMapping.DEFAULT, dz: DeadzoneConfig = DeadzoneConfig()) =
        InputConfig(mapping, dz, pauseOnDisconnect = true)

    @Test
    fun inputConfigAppliesEveryBindingForPlayerZero() {
        val bridge = NativeInputConfigBridge(api)
        assertEquals(XeStatus.OK, bridge.applyConfig(config()))
        val mapped = api.calls.filter { it.startsWith("setInputMapping") }
        assertEquals(XInputButton.entries.size, mapped.size)
        assertTrue(mapped.contains("setInputMapping(0,96,4096)")) // A button, 0x1000
        assertTrue(mapped.contains("setInputMapping(0,19,1)")) // dpad up
    }

    @Test
    fun rebindingUnbindsTheOldKeyWithMaskZero() {
        val bridge = NativeInputConfigBridge(api)
        bridge.applyConfig(config())
        api.calls.clear()
        val moved = (ControllerMapping.DEFAULT.rebind(XInputButton.A, 200) as com.xenia.fold7.input.RebindResult.Applied).mapping
        bridge.applyConfig(config(moved))
        assertTrue("old key 96 must be explicitly unbound", api.calls.contains("setInputMapping(0,96,0)"))
        assertTrue(api.calls.contains("setInputMapping(0,200,4096)"))
    }

    @Test
    fun deadzoneIsTheLargerStickValueClampedToNativeRange() {
        assertEquals(0.3f, NativeInputConfigBridge.nativeDeadzone(config(dz = DeadzoneConfig(0.1f, 0.3f, 0.2f))), 0f)
        assertEquals(0.5f, NativeInputConfigBridge.nativeDeadzone(config(dz = DeadzoneConfig(0.5f, 0.0f, 0.0f))), 0f)
        NativeInputConfigBridge(api).applyConfig(config(dz = DeadzoneConfig(0.1f, 0.3f, 0.2f)))
        assertTrue(api.calls.any { it.startsWith("setInputDeadzone(0,0.3") })
    }

    @Test
    fun firstNativeFailureIsReturnedButAllCallsAreStillMade() {
        api.statusFor["setInputMapping"] = XeStatus.INVALID_ARG
        val status = NativeInputConfigBridge(api).applyConfig(config())
        assertEquals(XeStatus.INVALID_ARG, status)
        assertTrue(api.calls.any { it.startsWith("setInputDeadzone") })
    }

    @Test
    fun failedApplyIsRetriedInFullNextTime() {
        val bridge = NativeInputConfigBridge(api)
        api.defaultStatus = XeStatus.NOT_INITIALIZED
        bridge.applyConfig(config())
        api.defaultStatus = XeStatus.OK
        api.calls.clear()
        assertEquals(XeStatus.OK, bridge.applyConfig(config()))
        assertEquals(XInputButton.entries.size, api.calls.count { it.startsWith("setInputMapping") })
    }

    @Test
    fun inputEventsReachNativeWithAllTwelveMotionFields() {
        val e = NativeInputEventBridge(api)
        e.pushKey(0, 96, true)
        e.pushMotion(0, 7, MotionAxes(1f, 2f, 3f, 4f, 5f, 6f, 7f, 8f, 9f, 10f))
        assertEquals(listOf("pushInputKey(0,96,true)", "pushInputMotion(0,7,1.0,2.0,3.0,4.0,5.0,6.0,7.0,8.0,9.0,10.0)"), api.calls)
    }

    @Test
    fun pauseStatusErrorAndConnectionReachNative() {
        api.coreStatusWord = 0x102
        api.lastErrorText = "boom"
        val b = NativeBridgesFactory.real(api, "/d")
        assertEquals(XeStatus.OK, b.runtime.setPaused(true))
        assertEquals(0x102, b.runtime.coreStatus())
        assertEquals("boom", b.runtime.lastError())
        assertEquals(XeStatus.OK, b.inputEvents.setConnected(0, false))
        assertEquals(listOf("setPaused(true)", "coreStatus", "lastError", "setInputConnected(0,false)"), api.calls)
    }

    // ---- factory + loader ----
    @Test
    fun factoryBuildsEveryBridgeOverTheSameApi() {
        val b = NativeBridgesFactory.real(api, "/data/drivers")
        b.runtime.setThermalMode(false)
        b.saf.unregisterFd("k")
        b.drivers.selectActive("d")
        b.inputEvents.pushKey(0, 1, false)
        assertEquals(4, api.calls.size)
    }

    @Test
    fun loaderReturnsTheApiWhenItLinksAndNullWhenItDoesNot() {
        assertTrue(NativeRuntimeLoader.load { api } === api)
        assertNull(NativeRuntimeLoader.load { UnlinkedNativeRuntimeApi() })
        assertNull(NativeRuntimeLoader.load { throw NoClassDefFoundError("NativeRuntime") })
        assertNull(NativeRuntimeLoader.load { throw ExceptionInInitializerError("clinit") })
        assertNull(NativeRuntimeLoader.load { throw IllegalStateException("odd") })
    }

    @Test
    fun theProbeReportsUnavailableForAnUnlinkedApiInsteadOfCrashing() {
        val d = NativeRuntimeProbe { UnlinkedNativeRuntimeApi() }.probe()
        assertTrue(d is NativeRuntimeDiagnostics.Unavailable)
    }
}
