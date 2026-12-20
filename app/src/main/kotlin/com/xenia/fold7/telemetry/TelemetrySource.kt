package com.xenia.fold7.telemetry

import com.xenia.fold7.nativebridge.TelemetryBridge
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flow
import com.xenia.fold7.nativebridge.isOk

/** Stream of HUD snapshots. Only collected while the HUD is visible (FR-TEL-4: default off, no cost when off). */
interface TelemetrySource {
    fun snapshots(): Flow<TelemetryParseResult>
}

/** Polls `xe_tel_snapshot_hud` through the bridge; never touches the emission path of the ring (consumer only). */
class NativeTelemetrySource(
    private val bridge: TelemetryBridge,
    private val pollIntervalMs: Long = 250,
) : TelemetrySource {
    override fun snapshots(): Flow<TelemetryParseResult> = flow {
        while (true) {
            val result = bridge.snapshotHud()
            val json = result.json
            emit(
                if (!result.status.isOk || json == null) {
                    TelemetryParseResult.Failure("snapshot unavailable: ${result.status}")
                } else {
                    TelemetrySnapshotParser.parse(json)
                },
            )
            delay(pollIntervalMs)
        }
    }
}

/**
 * Deterministic mock stream for M0 (no native ring yet). Emits JSON documents and runs them through
 * [TelemetrySnapshotParser], so the production parsing path is exercised. Values are synthetic and labelled
 * `host_simulated` - never measurements (AGENTS.md section 7).
 */
class MockTelemetrySource(private val pollIntervalMs: Long = 250) : TelemetrySource {
    override fun snapshots(): Flow<TelemetryParseResult> = flow {
        var tick = 0L
        while (true) {
            emit(TelemetrySnapshotParser.parse(MockTelemetryJson.at(tick)))
            tick++
            delay(pollIntervalMs)
        }
    }
}

object MockTelemetryJson {
    /** Synthetic 30 FPS session that slowly warms up: tier 0 -> 1 -> 2 over ~240 ticks, then cools. */
    fun at(tick: Long): String {
        val phase = (tick % 480).toInt()
        val headroom = if (phase < 240) 0.40f + phase * 0.0023f else 0.95f - (phase - 240) * 0.0023f
        val tier = when {
            headroom >= 0.95f -> 2
            headroom >= 0.80f -> 1
            else -> 0
        }
        val target = when (tier) { 2 -> 24; else -> 30 }
        val frameUs = 1_000_000 / target + (tick % 5) * 120
        val stalls = tick / 40
        return """
            {"schema_version":"1.0.0",
             "session":{"title_id":"00000000","device_model":"host-simulated","host_page_size_bytes":16384,
               "driver_name":"Mock Turnip A8xx","driver_sha256":"${"0".repeat(64)}","driver_status":"Unverified",
               "tu_debug_sysmem":false,"audio_mode":"AAudioExclusiveLowLatency","verification_status":"host_simulated"},
             "summary":{"frame_count":${tick + 1},"dropped_records":0,"fps_median":$target,
               "frame_time_p95_ms":${"%.1f".format(java.util.Locale.ROOT, frameUs / 1000f + 0.4f)},
               "frame_time_p99_ms":${"%.1f".format(java.util.Locale.ROOT, frameUs / 1000f + 0.9f)},
               "shader_compile_stalls_total":$stalls,"pipeline_cache_hit_rate":0.985,"audio_underruns_total":0,
               "peak_thermal_tier":$tier},
             "latest":{"timestamp_ns":${tick * 250_000_000},"frame_index":$tick,"record_kind":"frame",
               "frame_time_us":$frameUs,"thermal_headroom":${"%.3f".format(java.util.Locale.ROOT, headroom)},"thermal_tier":$tier,
               "adpf_target_fps":$target,"flags":0}}
        """.trimIndent()
    }
}
