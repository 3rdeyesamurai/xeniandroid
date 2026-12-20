package com.xenia.fold7.telemetry

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.Json

sealed interface TelemetryParseResult {
    data class Success(val snapshot: TelemetrySnapshot) : TelemetryParseResult

    data class Failure(val reason: String) : TelemetryParseResult
}

/**
 * Parses telemetry documents into [TelemetrySnapshot]. Accepts the shape of telemetry_ring.schema.json
 * (`schema_version`, `session`, `summary`, `records[]`) and, for `xe_tel_snapshot_hud`, an optional single
 * `latest` record that takes precedence over the last element of `records`.
 *
 * ASSUMPTION (reported to Backend/Architect): the contract names the HUD call "latest HUD summary snapshot" JSON but
 * defines no schema for it; this parser treats it as the export schema with `latest` in place of `records`.
 */
object TelemetrySnapshotParser {
    const val SUPPORTED_MAJOR = "1"

    private val json = Json { ignoreUnknownKeys = true }

    fun parse(text: String): TelemetryParseResult {
        val doc = try {
            json.decodeFromString(Document.serializer(), text)
        } catch (e: SerializationException) {
            return TelemetryParseResult.Failure("malformed telemetry JSON: ${e.message?.lineSequence()?.firstOrNull()}")
        } catch (e: IllegalArgumentException) {
            return TelemetryParseResult.Failure("malformed telemetry JSON: ${e.message?.lineSequence()?.firstOrNull()}")
        }
        if (doc.schemaVersion.substringBefore('.') != SUPPORTED_MAJOR) {
            return TelemetryParseResult.Failure("unsupported schema_version ${doc.schemaVersion}")
        }
        val record = doc.latest ?: doc.records.lastOrNull()
            ?: return TelemetryParseResult.Failure("no frame record in snapshot")
        val tier = ThermalTier.fromCode(record.thermalTier)
            ?: return TelemetryParseResult.Failure("invalid thermal_tier ${record.thermalTier}")
        if (record.flags !in 0..TelemetryFlags.MAX) {
            return TelemetryParseResult.Failure("invalid flags ${record.flags}")
        }
        val s = doc.session
        val frameMs = record.frameTimeUs / 1000f
        return TelemetryParseResult.Success(
            TelemetrySnapshot(
                schemaVersion = doc.schemaVersion,
                titleId = s.titleId,
                fps = if (record.frameTimeUs > 0) 1_000_000f / record.frameTimeUs else 0f,
                frameTimeMs = frameMs,
                frameTimeP95Ms = doc.summary.frameTimeP95Ms,
                frameTimeP99Ms = doc.summary.frameTimeP99Ms,
                thermalTier = tier,
                thermalHeadroom = record.thermalHeadroom,
                adpfTargetFps = record.adpfTargetFps,
                shaderCompileStallsTotal = doc.summary.shaderCompileStallsTotal,
                pipelineCacheHitRate = doc.summary.pipelineCacheHitRate,
                audioUnderrunsTotal = doc.summary.audioUnderrunsTotal,
                audioMode = s.audioMode,
                driverName = s.driverName,
                driverStatus = s.driverStatus,
                hostPageSizeBytes = s.hostPageSizeBytes,
                tuDebugSysmem = s.tuDebugSysmem,
                verificationStatus = s.verificationStatus,
                frameIndex = record.frameIndex,
                flags = record.flags,
            ),
        )
    }

    @Serializable
    private data class Document(
        @SerialName("schema_version") val schemaVersion: String,
        val session: Session,
        val summary: Summary,
        val latest: Record? = null,
        val records: List<Record> = emptyList(),
    )

    @Serializable
    private data class Session(
        @SerialName("title_id") val titleId: String? = null,
        @SerialName("host_page_size_bytes") val hostPageSizeBytes: Int,
        @SerialName("driver_name") val driverName: String,
        @SerialName("driver_status") val driverStatus: String,
        @SerialName("tu_debug_sysmem") val tuDebugSysmem: Boolean,
        @SerialName("audio_mode") val audioMode: String,
        @SerialName("verification_status") val verificationStatus: String,
    )

    @Serializable
    private data class Summary(
        @SerialName("frame_time_p95_ms") val frameTimeP95Ms: Float,
        @SerialName("frame_time_p99_ms") val frameTimeP99Ms: Float,
        @SerialName("shader_compile_stalls_total") val shaderCompileStallsTotal: Long,
        @SerialName("pipeline_cache_hit_rate") val pipelineCacheHitRate: Float,
        @SerialName("audio_underruns_total") val audioUnderrunsTotal: Long,
    )

    @Serializable
    private data class Record(
        @SerialName("frame_index") val frameIndex: Long,
        @SerialName("frame_time_us") val frameTimeUs: Long,
        @SerialName("thermal_headroom") val thermalHeadroom: Float,
        @SerialName("thermal_tier") val thermalTier: Int,
        @SerialName("adpf_target_fps") val adpfTargetFps: Int,
        /** u8 at TelemetrySlot offset 51. Optional on the wire for pre-flags emitters; absent means 0. */
        val flags: Int = 0,
    )
}
