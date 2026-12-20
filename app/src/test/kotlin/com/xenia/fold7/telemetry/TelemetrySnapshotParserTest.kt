package com.xenia.fold7.telemetry

import com.xenia.fold7.nativebridge.HudSnapshotJson
import com.xenia.fold7.nativebridge.TelemetryBridge
import com.xenia.fold7.nativebridge.XeStatus
import java.io.File
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TelemetrySnapshotParserTest {
    private val sample = File("../docs/architecture/contracts/examples/telemetry-export.sample.json").readText()

    private fun ok(text: String) = (TelemetrySnapshotParser.parse(text) as TelemetryParseResult.Success).snapshot

    private fun failure(text: String) = (TelemetrySnapshotParser.parse(text) as TelemetryParseResult.Failure).reason

    @Test
    fun parsesTheContractExportSampleUsingTheLastRecord() {
        val s = ok(sample)
        assertEquals("1.0.0", s.schemaVersion)
        assertEquals("544307D5", s.titleId)
        assertEquals(16384, s.hostPageSizeBytes)
        assertEquals("Verified", s.driverStatus)
        assertEquals("AAudioExclusiveLowLatency", s.audioMode)
        assertEquals(33.4f, s.frameTimeP95Ms!!, 0.001f)
        assertEquals(0.985f, s.pipelineCacheHitRate!!, 0.0001f)
        assertEquals(ThermalTier.Cool, s.thermalTier)
        assertEquals(30, s.adpfTargetFps)
        assertFalse("sample is host_simulated", s.isOnDeviceMeasured)
        assertEquals(2L, s.frameIndex)
    }

    @Test
    fun fpsIsDerivedFromFrameTime() {
        assertEquals(30f, ok(MockTelemetryJson.at(0)).fps, 0.05f)
    }

    @Test
    fun latestRecordTakesPrecedenceOverRecordsArray() {
        val text = MockTelemetryJson.at(7)
        assertTrue(text.contains("\"latest\""))
        assertEquals(7L, ok(text).frameIndex)
    }

    @Test
    fun unknownFieldsAreIgnoredForForwardCompatibility() {
        val future = sample.replace("\"schema_version\": \"1.0.0\",", "\"schema_version\": \"1.1.0\", \"future\": {\"a\": 1},")
        assertEquals("1.1.0", ok(future).schemaVersion)
    }

    @Test
    fun rejectsUnsupportedMajorVersion() {
        assertTrue(failure(sample.replace("\"1.0.0\"", "\"2.0.0\"")).contains("unsupported schema_version"))
    }

    @Test
    fun rejectsMalformedAndIncompleteDocuments() {
        assertTrue(failure("{oops").startsWith("malformed"))
        assertTrue(failure("").startsWith("malformed"))
        assertTrue(failure("{\"schema_version\":\"1.0.0\"}").startsWith("malformed")) // missing session/summary
    }

    @Test
    fun rejectsDocumentsWithoutAnyRecord() {
        val noRecords = sample.substringBefore("\"records\"").trimEnd().trimEnd(',') + "}"
        assertEquals("no frame record in snapshot", failure(noRecords))
    }

    @Test
    fun rejectsInvalidThermalTier() {
        assertTrue(failure(MockTelemetryJson.at(0).replace("\"thermal_tier\":0", "\"thermal_tier\":9")).contains("thermal_tier"))
    }

    @Test
    fun mockStreamCoversAllThermalTiersAndAlwaysParses() {
        val tiers = (0L until 480L).map { ok(MockTelemetryJson.at(it)).thermalTier }.toSet()
        assertEquals(ThermalTier.entries.toSet(), tiers)
        val snap = ok(MockTelemetryJson.at(0))
        assertFalse(snap.isOnDeviceMeasured)
        assertEquals("host_simulated", snap.verificationStatus)
    }

    @Test
    fun flagsAreParsedFromTheSlotBitmaskAtOffset51() {
        val s = ok(MockTelemetryJson.at(0).replace("\"flags\":0", "\"flags\":7"))
        assertEquals(7, s.flags)
        assertTrue(s.thermalModeFlag)
        assertTrue(s.sysmemFallbackFlag)
        assertTrue(s.hudOnFlag)
        val one = ok(MockTelemetryJson.at(0).replace("\"flags\":0", "\"flags\":2"))
        assertFalse(one.thermalModeFlag)
        assertTrue(one.sysmemFallbackFlag)
        assertFalse(one.hudOnFlag)
    }

    @Test
    fun reservedFlagBitsArePreservedAndMaxValueIsAccepted() {
        val s = ok(MockTelemetryJson.at(0).replace("\"flags\":0", "\"flags\":255"))
        assertEquals(255, s.flags)
        assertEquals(0xF8, s.flags and 0xF8)
    }

    @Test
    fun missingFlagsDefaultToZeroForPreFlagsEmitters() {
        val s = ok(MockTelemetryJson.at(0).replace(",\"flags\":0", ""))
        assertEquals(0, s.flags)
        assertFalse(s.thermalModeFlag)
    }

    @Test
    fun contractSampleCarriesFlagsAndParsesThem() {
        assertTrue(sample.contains("\"flags\""))
        assertEquals(0, ok(sample).flags)
    }

    @Test
    fun rejectsOutOfRangeFlags() {
        assertTrue(failure(MockTelemetryJson.at(0).replace("\"flags\":0", "\"flags\":256")).contains("flags"))
        assertTrue(failure(MockTelemetryJson.at(0).replace("\"flags\":0", "\"flags\":-1")).contains("flags"))
    }

    @Test
    fun nativeSourceReportsBridgeFailuresAndParsesGoodJson() = runBlocking {
        var n = 0
        val bridge = object : TelemetryBridge {
            override fun snapshotHud(): HudSnapshotJson = when (n++) {
                0 -> HudSnapshotJson(XeStatus.RING_EMPTY, null)
                1 -> HudSnapshotJson(XeStatus.OK, "garbage")
                else -> HudSnapshotJson(XeStatus.OK, MockTelemetryJson.at(1))
            }

            override fun export(outPath: String, format: com.xenia.fold7.nativebridge.TelemetryExportFormat) = XeStatus.OK
        }
        val results = NativeTelemetrySource(bridge, pollIntervalMs = 0).snapshots().take(3).toList()
        assertTrue((results[0] as TelemetryParseResult.Failure).reason.contains("RING_EMPTY"))
        assertTrue(results[1] is TelemetryParseResult.Failure)
        assertTrue(results[2] is TelemetryParseResult.Success)
    }
}
