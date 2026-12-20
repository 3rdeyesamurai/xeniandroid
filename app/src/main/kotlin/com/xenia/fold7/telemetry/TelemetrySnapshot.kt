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

/** Bitmask of `TelemetrySlot.flags` (telemetry_ring.schema.json `records[].flags`): bit0 thermal_mode, bit1 sysmem_fallback, bit2 hud_on. */
object TelemetryFlags {
    const val THERMAL_MODE = 0x01
    const val SYSMEM_FALLBACK = 0x02
    const val HUD_ON = 0x04
    const val MAX = 0xFF
}

/** What the HUD needs (FR-TEL-3). Derived from one `xe_tel_snapshot_hud` JSON document. */
data class TelemetrySnapshot(
    val schemaVersion: String,
    val titleId: String?,
    val fps: Float,
    val frameTimeMs: Float,
    /** Null when the source does not report percentiles (the native HUD snapshot carries only the latest slot). */
    val frameTimeP95Ms: Float?,
    val frameTimeP99Ms: Float?,
    val thermalTier: ThermalTier,
    val thermalHeadroom: Float?,
    val adpfTargetFps: Int,
    val shaderCompileStallsTotal: Long?,
    val pipelineCacheHitRate: Float?,
    val audioUnderrunsTotal: Long?,
    val audioMode: String,
    val driverName: String,
    val driverStatus: String,
    val hostPageSizeBytes: Int,
    val tuDebugSysmem: Boolean,
    /** `host_simulated` or `on_device_measured` (honesty rule, AGENTS.md section 7). */
    val verificationStatus: String,
    val frameIndex: Long,
    /** Raw `TelemetrySlot.flags` (u8 at offset 51). Reserved bits 3..7 are preserved but not interpreted. */
    val flags: Int = 0,
) {
    val thermalModeFlag: Boolean get() = flags and TelemetryFlags.THERMAL_MODE != 0
    val sysmemFallbackFlag: Boolean get() = flags and TelemetryFlags.SYSMEM_FALLBACK != 0
    val hudOnFlag: Boolean get() = flags and TelemetryFlags.HUD_ON != 0

    val isOnDeviceMeasured: Boolean get() = verificationStatus == "on_device_measured"
}
