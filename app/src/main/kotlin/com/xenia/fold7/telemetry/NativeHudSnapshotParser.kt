package com.xenia.fold7.telemetry

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.Json

/** App-side facts the compact native snapshot does not carry; supplied by the shell (never invented here). */
data class NativeSessionInfo(
    val driverName: String,
    val driverStatus: String,
    val hostPageSizeBytes: Int,
    val tuDebugSysmem: Boolean,
) {
    companion object {
        val UNKNOWN = NativeSessionInfo("unknown", "Unverified", 0, false)
    }
}

/**
 * Parses the *real* `xe_tel_snapshot_hud` document emitted by `telemetry_ring`:
 * `{"frame_index":N,"fps":F,"frame_time_us":N,"thermal_tier":0..2,"adpf_target_fps":N,"dropped_records":N,
 * "thermal_headroom":F,"shader_compile_stalls_total":N,"pipeline_cache_hit_rate":F,
 * "audio_underruns_total":N,"driver_name":"..."}`. `thermal_headroom` is present only once the platform has given a
 * reading. Stall, cache and audio fields are present only after their producer has reported a sample; a missing field
 * stays null and the HUD shows "n/a". Percentiles are still absent from this compact snapshot.
 *
 * `driver_name` is the driver that renders. The app's own selection ([NativeSessionInfo]: name, badge status, sysmem
 * choice) describes it only when it is that driver; otherwise the snapshot carries native's name with an empty status,
 * which the HUD shows without a badge.
 *
 * Honesty (AGENTS.md section 7): the snapshot says nothing about where the numbers came from, so the data-source claim is made
 * here from facts the app knows. Frames that came from the native ring on a physical device are `on_device_measured`; the same
 * ring on an emulator or any non-device host is `host_simulated`. An empty ring (frame_index 0 and no frame time) is a
 * [TelemetryParseResult.Failure], never a zero-filled "measurement".
 */
object NativeHudSnapshotParser {
    private val json = Json { ignoreUnknownKeys = true }

    fun parse(text: String, session: NativeSessionInfo, physicalDevice: Boolean): TelemetryParseResult {
        val doc = try {
            json.decodeFromString(Compact.serializer(), text)
        } catch (e: SerializationException) {
            return TelemetryParseResult.Failure("malformed native HUD snapshot: ${e.message?.lineSequence()?.firstOrNull()}")
        } catch (e: IllegalArgumentException) {
            return TelemetryParseResult.Failure("malformed native HUD snapshot: ${e.message?.lineSequence()?.firstOrNull()}")
        }
        if (doc.frameIndex <= 0L && doc.frameTimeUs <= 0L) {
            return TelemetryParseResult.Failure("No frames in the native telemetry ring yet")
        }
        val tier = ThermalTier.fromCode(doc.thermalTier)
            ?: return TelemetryParseResult.Failure("invalid thermal_tier ${doc.thermalTier}")
        val selectionRenders = doc.driverName == null || doc.driverName == session.driverName
        return TelemetryParseResult.Success(
            TelemetrySnapshot(
                schemaVersion = SCHEMA,
                titleId = null,
                fps = if (doc.frameTimeUs > 0) 1_000_000f / doc.frameTimeUs else 0f,
                frameTimeMs = doc.frameTimeUs / 1000f,
                frameTimeP95Ms = null,
                frameTimeP99Ms = null,
                thermalTier = tier,
                thermalHeadroom = doc.thermalHeadroom?.toFloat(),
                adpfTargetFps = doc.adpfTargetFps,
                shaderCompileStallsTotal = doc.shaderCompileStallsTotal,
                pipelineCacheHitRate = doc.pipelineCacheHitRate?.toFloat(),
                audioUnderrunsTotal = doc.audioUnderrunsTotal,
                audioMode = "",
                driverName = doc.driverName ?: session.driverName,
                driverStatus = if (selectionRenders) session.driverStatus else "",
                hostPageSizeBytes = session.hostPageSizeBytes,
                tuDebugSysmem = selectionRenders && session.tuDebugSysmem,
                verificationStatus = if (physicalDevice) ON_DEVICE_MEASURED else HOST_SIMULATED,
                frameIndex = doc.frameIndex,
                flags = 0,
            ),
        )
    }

    const val SCHEMA = "1.0.0"
    const val ON_DEVICE_MEASURED = "on_device_measured"
    const val HOST_SIMULATED = "host_simulated"

    @Serializable
    private data class Compact(
        @SerialName("frame_index") val frameIndex: Long = 0,
        val fps: Double = 0.0,
        @SerialName("frame_time_us") val frameTimeUs: Long = 0,
        @SerialName("thermal_tier") val thermalTier: Int = 0,
        @SerialName("adpf_target_fps") val adpfTargetFps: Int = 0,
        @SerialName("dropped_records") val droppedRecords: Long = 0,
        @SerialName("thermal_headroom") val thermalHeadroom: Double? = null,
        @SerialName("shader_compile_stalls_total") val shaderCompileStallsTotal: Long? = null,
        @SerialName("pipeline_cache_hit_rate") val pipelineCacheHitRate: Double? = null,
        @SerialName("audio_underruns_total") val audioUnderrunsTotal: Long? = null,
        @SerialName("driver_name") val driverName: String? = null,
    )
}

/** Best-effort "is this a real handset" check for the HUD data-source badge. Pure so it is unit-testable. */
object DeviceKind {
    fun isPhysicalDevice(fingerprint: String?, hardware: String?, product: String?): Boolean {
        val fp = fingerprint.orEmpty().lowercase()
        val hw = hardware.orEmpty().lowercase()
        val prod = product.orEmpty().lowercase()
        val emulated = fp.startsWith("generic") || fp.contains("emulator") || fp.contains("sdk_gphone") ||
            hw == "goldfish" || hw == "ranchu" || prod.contains("sdk") || prod.contains("emulator")
        return !emulated
    }
}
