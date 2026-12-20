package com.xenia.fold7.telemetry

/** 0 Cool, 1 Warm (T1), 2 Throttled (T2) - telemetry_ring.md TelemetrySlot.thermal_tier. */
enum class ThermalTier(val code: Int, val label: String) {
    Cool(0, "Cool"),
    Warm(1, "Warm"),
    Throttled(2, "Throttled"),
    ;

    companion object {
        fun fromCode(code: Int): ThermalTier? = entries.firstOrNull { it.code == code }
    }
}

/** What the HUD needs (FR-TEL-3). Derived from one `xe_tel_snapshot_hud` JSON document. */
data class TelemetrySnapshot(
    val schemaVersion: String,
    val titleId: String?,
    val fps: Float,
    val frameTimeMs: Float,
    val frameTimeP95Ms: Float,
    val frameTimeP99Ms: Float,
    val thermalTier: ThermalTier,
    val thermalHeadroom: Float,
    val adpfTargetFps: Int,
    val shaderCompileStallsTotal: Long,
    val pipelineCacheHitRate: Float,
    val audioUnderrunsTotal: Long,
    val audioMode: String,
    val driverName: String,
    val driverStatus: String,
    val hostPageSizeBytes: Int,
    val tuDebugSysmem: Boolean,
    /** `host_simulated` or `on_device_measured` (honesty rule, AGENTS.md section 7). */
    val verificationStatus: String,
    val frameIndex: Long,
) {
    val isOnDeviceMeasured: Boolean get() = verificationStatus == "on_device_measured"
}
