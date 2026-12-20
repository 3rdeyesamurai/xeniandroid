package com.xenia.fold7.telemetry

import com.xenia.fold7.drivers.DriverBadgeKind
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** design/HANDOFF section 6: mandatory data-source badge, exact copy, derived values, layout constants. */
class HudModelTest {
    private fun snapshot(json: String = MockTelemetryJson.at(0)): TelemetrySnapshot =
        (TelemetrySnapshotParser.parse(json) as TelemetryParseResult.Success).snapshot

    private val simulated = snapshot()
    private val measured = snapshot(MockTelemetryJson.at(0).replace("host_simulated", "on_device_measured"))

    @Test
    fun simulatedTelemetryShowsTheExactSimulatedBadge() {
        assertFalse(simulated.isOnDeviceMeasured)
        val m = HudModel.from(simulated, null, null)
        assertEquals("SIMULATED DATA", m.badge.text)
        assertFalse(m.badge.onDeviceMeasured)
        assertFalse("the old '(host)' suffix is dropped", m.badge.text.contains("host"))
    }

    @Test
    fun measuredTelemetrySwitchesToOnDevice() {
        val m = HudModel.from(measured, null, null)
        assertEquals("ON-DEVICE", m.badge.text)
        assertTrue(m.badge.onDeviceMeasured)
    }

    @Test
    fun theBadgeIsPresentEvenBeforeAnyTelemetryArrives() {
        val waiting = HudModel.from(null, null, null)
        assertEquals("SIMULATED DATA", waiting.badge.text)
        assertEquals("Waiting for telemetry\u2026", waiting.message)
        assertEquals("parse failed", HudModel.from(null, "parse failed", null).message)
        assertTrue(waiting.pills.isEmpty() && waiting.details.isEmpty())
    }

    @Test
    fun badgeIsAnUnconditionalFirstClassFieldNotAnOptionalRow() {
        // The model has no way to omit it: every call path yields a badge whose text is one of the two allowed strings.
        for (s in listOf(null, simulated, measured)) {
            assertTrue(HudModel.from(s, null, null).badge.text in setOf(HudModel.SIMULATED, HudModel.ON_DEVICE))
        }
        assertNotNull(HudModel.from(simulated, null, null).badge.contentDescription)
    }

    @Test
    fun pillsAreFpsOnePercentLowThermalAndMemoryPath() {
        val m = HudModel.from(simulated, null, null)
        assertEquals(listOf("FPS", "1% LOW", "THERMAL", "GMEM"), m.pills.map { it.label })
        assertEquals("30.0", m.pills[0].value)
        assertEquals("Cool T0", m.pills[2].value)
    }

    @Test
    fun onePercentLowIsDerivedFromP99() {
        assertEquals(1000f / 45.8f, HudModel.onePercentLowFps(45.8f)!!, 0.001f)
        assertNull(HudModel.onePercentLowFps(0f))
    }

    @Test
    fun driverRowUsesTheRegistryBadgeSoPendingPinIsNeverShownAsVerified() {
        val pending = HudModel.from(simulated, null, DriverBadgeKind.PendingPin).details.single { it.label == "Driver" }
        assertEquals("Mock Turnip A8xx, Hash pending pin", pending.value)
        assertFalse(pending.value.contains("Verified"))
        val fallback = HudModel.from(simulated, null, null).details.single { it.label == "Driver" }
        assertEquals("Mock Turnip A8xx, Unverified", fallback.value)
    }

    @Test
    fun detailRowsMatchTheSpecLabels() {
        val labels = HudModel.from(simulated, null, null).details.map { it.label }
        assertEquals(
            listOf("Frame time p95 / p99", "ADPF target / actual", "Thermal headroom", "Shader stalls", "Pipeline cache hit", "Audio underruns", "Driver", "Page size"),
            labels,
        )
    }

    @Test
    fun hudIsStillDefaultOff() = assertFalse(HudUiState().enabled)

    @Test
    fun hudSourceUsesTheDesignSystemStylesAndLayoutConstants() {
        val src = File("src/main/kotlin/com/xenia/fold7/telemetry/HudOverlay.kt").readText()
        assertTrue(src.contains("XeniaHudTextStyles.monoBody"))
        assertTrue(src.contains("XeniaHudTextStyles.valueCompact"))
        assertTrue(src.contains("widthIn(max = 420.dp)"))
        assertTrue(src.contains("MAX_HUD_FONT_SCALE = 1.3f"))
        assertTrue("HUD must not intercept touches", !Regex("""clickable|pointerInput|detectTapGestures""").containsMatchIn(src))
    }

    @Test
    fun designSystemHudStylesAreMonoTabularAtTheSpecifiedSizes() {
        val v = com.xenia.fold7.ui.theme.XeniaHudTextStyles.valueCompact
        val d = com.xenia.fold7.ui.theme.XeniaHudTextStyles.monoBody
        assertEquals(14f, v.fontSize.value, 0f)
        assertEquals(13f, d.fontSize.value, 0f)
        assertEquals(20f, d.lineHeight.value, 0f)
        assertEquals("tnum", v.fontFeatureSettings)
        assertEquals("tnum", d.fontFeatureSettings)
        assertEquals(androidx.compose.ui.text.font.FontFamily.Monospace, v.fontFamily)
    }
}
