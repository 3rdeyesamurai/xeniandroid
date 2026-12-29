package com.xenia.fold7.telemetry

import com.xenia.fold7.drivers.DriverBadgeKind
import com.xenia.fold7.nativebridge.HudSnapshotJson
import com.xenia.fold7.nativebridge.TelemetryBridge
import com.xenia.fold7.nativebridge.TelemetryExportFormat
import com.xenia.fold7.nativebridge.XeStatus
import com.xenia.fold7.nativebridge.fake.RecordingNativeRuntimeApi
import com.xenia.fold7.nativebridge.NativeTelemetryBridge
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class NativeHudSnapshotParserTest {
    /** Exactly the shape xe_tel_snapshot_hud formats in telemetry_ring/src/lib.rs. */
    private val realDoc = "{\"frame_index\":120,\"fps\":29.9,\"frame_time_us\":33400,\"thermal_tier\":1,\"adpf_target_fps\":30,\"dropped_records\":2}"
    private val session = NativeSessionInfo("user-turnip-27e400a39cae", "Verified", 16384, true)

    private fun ok(doc: String, physical: Boolean) =
        (NativeHudSnapshotParser.parse(doc, session, physical) as TelemetryParseResult.Success).snapshot

    @Test
    fun realCompactSnapshotParsesAndLeavesUnreportedStatsNull() {
        val s = ok(realDoc, physical = true)
        assertEquals(120L, s.frameIndex)
        assertEquals(29.94f, s.fps, 0.01f)
        assertEquals(33.4f, s.frameTimeMs, 0.001f)
        assertEquals(ThermalTier.Warm, s.thermalTier)
        assertEquals(30, s.adpfTargetFps)
        assertNull(s.frameTimeP95Ms)
        assertNull(s.frameTimeP99Ms)
        assertNull(s.thermalHeadroom)
        assertNull(s.shaderCompileStallsTotal)
        assertNull(s.pipelineCacheHitRate)
        assertNull(s.audioUnderrunsTotal)
        assertEquals("user-turnip-27e400a39cae", s.driverName)
        assertEquals(16384, s.hostPageSizeBytes)
        assertTrue(s.tuDebugSysmem)
    }

    @Test
    fun nativeRingOnAPhysicalDeviceIsOnDeviceMeasured() {
        assertTrue(ok(realDoc, physical = true).isOnDeviceMeasured)
        val model = HudModel.from(ok(realDoc, true), null, DriverBadgeKind.Verified)
        assertEquals(HudModel.ON_DEVICE, model.badge.text)
        assertTrue(model.badge.onDeviceMeasured)
    }

    @Test
    fun nativeRingOnAnEmulatorIsStillSimulatedData() {
        val s = ok(realDoc, physical = false)
        assertFalse(s.isOnDeviceMeasured)
        assertEquals(HudModel.SIMULATED, HudModel.from(s, null, null).badge.text)
    }

    @Test
    fun reportedHudCountersAreShownFromTheCompactSnapshot() {
        val doc = realDoc.dropLast(1) +
            ",\"shader_compile_stalls_total\":4,\"pipeline_cache_hit_rate\":0.9750,\"audio_underruns_total\":1}"
        val s = ok(doc, physical = true)
        assertEquals(4L, s.shaderCompileStallsTotal)
        assertEquals(0.975f, s.pipelineCacheHitRate!!, 0.0001f)
        assertEquals(1L, s.audioUnderrunsTotal)
        val details = HudModel.from(s, null, DriverBadgeKind.Verified).details.associate { it.label to it.value }
        assertEquals("4", details["Shader stalls"])
        assertEquals("97.5%", details["Pipeline cache hit"])
        assertEquals("1", details["Audio underruns"])
    }

    @Test
    fun unreportedStatsShowNotAvailableNeverZero() {
        val model = HudModel.from(ok(realDoc, true), null, DriverBadgeKind.Verified)
        val details = model.details.associate { it.label to it.value }
        assertEquals("n/a", details["Frame time p95 / p99"])
        assertEquals("n/a", details["Thermal headroom"])
        assertEquals("n/a", details["Shader stalls"])
        assertEquals("n/a", details["Pipeline cache hit"])
        assertEquals("n/a", details["Audio underruns"])
        assertEquals("n/a", model.pills.single { it.label == "1% LOW" }.value)
        assertEquals("user-turnip-27e400a39cae, Verified", details["Driver"])
    }

    @Test
    fun aDriverThatIsOnlySelectedIsNeverShownAsTheOneThatRenders() {
        val doc = realDoc.dropLast(1) + ",\"thermal_headroom\":0.937,\"driver_name\":\"System Vulkan driver\"}"
        val s = ok(doc, physical = true)
        assertEquals("System Vulkan driver", s.driverName)
        assertEquals("", s.driverStatus)
        assertFalse(s.tuDebugSysmem)
        assertEquals(0.937f, s.thermalHeadroom!!, 0.0005f)
        val model = HudModel.from(s, null, DriverBadgeKind.Verified)
        val details = model.details.associate { it.label to it.value }
        assertEquals("System Vulkan driver", details["Driver"])
        assertEquals("0.94", details["Thermal headroom"])
        assertEquals("GMEM", model.pills.last().label)
    }

    @Test
    fun theSelectedDriverKeepsItsBadgeWhenNativeSaysItRenders() {
        val doc = realDoc.dropLast(1) + ",\"driver_name\":\"user-turnip-27e400a39cae\"}"
        val s = ok(doc, physical = true)
        assertTrue(s.tuDebugSysmem)
        val driver = HudModel.from(s, null, DriverBadgeKind.Verified).details.single { it.label == "Driver" }
        assertEquals("user-turnip-27e400a39cae, Verified", driver.value)
    }

    @Test
    fun anEmptyRingIsAFailureNotAZeroFilledMeasurement() {
        val empty = "{\"frame_index\":0,\"fps\":0.0,\"frame_time_us\":0,\"thermal_tier\":0,\"adpf_target_fps\":30,\"dropped_records\":0}"
        val r = NativeHudSnapshotParser.parse(empty, session, true)
        assertTrue(r is TelemetryParseResult.Failure)
        assertTrue((r as TelemetryParseResult.Failure).reason.contains("No frames"))
    }

    @Test
    fun malformedAndOutOfRangeDocsFail() {
        assertTrue(NativeHudSnapshotParser.parse("nope", session, true) is TelemetryParseResult.Failure)
        assertTrue(NativeHudSnapshotParser.parse(realDoc.replace("\"thermal_tier\":1", "\"thermal_tier\":7"), session, true) is TelemetryParseResult.Failure)
    }

    // ---- source selection ----
    private class StubBridge(var next: () -> HudSnapshotJson) : TelemetryBridge {
        override fun snapshotHud() = next()

        override fun export(outPath: String, format: TelemetryExportFormat) = XeStatus.OK
    }

    @Test
    fun nativeSourceUsesTheCompactParserAndTagsItOnDevice() {
        val src = NativeTelemetrySource(StubBridge { HudSnapshotJson(XeStatus.OK, realDoc) }, sessionInfo = { session })
        val r = src.pollOnce() as TelemetryParseResult.Success
        assertTrue(r.snapshot.isOnDeviceMeasured)
    }

    @Test
    fun aFullSchemaDocumentKeepsItsOwnDeclaredDataSource() {
        val src = NativeTelemetrySource(StubBridge { HudSnapshotJson(XeStatus.OK, MockTelemetryJson.at(3)) })
        val r = src.pollOnce() as TelemetryParseResult.Success
        assertFalse("host_simulated in the document must win over the transport", r.snapshot.isOnDeviceMeasured)
    }

    @Test
    fun nativeSourceSurvivesALinkErrorAndRingFailure() {
        val link = NativeTelemetrySource(StubBridge { throw UnsatisfiedLinkError("x") })
        assertTrue((link.pollOnce() as TelemetryParseResult.Failure).reason.contains("UnsatisfiedLinkError"))
        val failing = NativeTelemetrySource(NativeTelemetryBridge(RecordingNativeRuntimeApi().apply { hudJson = "{}" }))
        assertTrue(failing.pollOnce() is TelemetryParseResult.Failure)
    }

    @Test
    fun physicalDeviceHeuristic() {
        assertTrue(DeviceKind.isPhysicalDevice("samsung/e3qxxx/e3q:16/BP2A/1:user/release-keys", "qcom", "e3qxxx"))
        assertFalse(DeviceKind.isPhysicalDevice("generic_x86_64/sdk_gphone64_x86_64/emu64xa:16/x:userdebug/dev-keys", "ranchu", "sdk_gphone64_x86_64"))
        assertFalse(DeviceKind.isPhysicalDevice("google/sdk_gphone/x", "goldfish", "x"))
        assertTrue(DeviceKind.isPhysicalDevice(null, null, null))
    }
}
