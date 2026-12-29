package com.xenia.fold7.telemetry

import com.xenia.fold7.drivers.DriverBadgeKind
import java.util.Locale

/** Row 1 of the HUD. Mandatory and never dismissible (honesty rule, AGENTS.md section 7; design/HANDOFF section 6). */
data class HudBadge(val text: String, val onDeviceMeasured: Boolean) {
    val contentDescription: String
        get() = if (onDeviceMeasured) "Telemetry measured on this device" else "Simulated data, not measured on a device"
}

data class HudPill(val label: String, val value: String)

data class HudDetail(val label: String, val value: String)

/**
 * Everything the HUD draws, as plain data so the mandatory badge, the copy and the derived values are unit-testable.
 * The badge is built unconditionally: it is SIMULATED DATA unless the snapshot says it was measured on a device.
 */
data class HudModel(
    val badge: HudBadge,
    val pills: List<HudPill>,
    val details: List<HudDetail>,
    /** Shown instead of pills/details while there is no snapshot. */
    val message: String?,
) {
    companion object {
        const val SIMULATED = "SIMULATED DATA"
        const val ON_DEVICE = "ON-DEVICE"

        /** Pill values are shown rounded to one decimal. */
        private fun f1(v: Float) = String.format(Locale.ROOT, "%.1f", v)

        /** 1% low FPS is derived from the p99 frame time (no contract field): 1000 / p99 ms. */
        fun onePercentLowFps(frameTimeP99Ms: Float?): Float? = if (frameTimeP99Ms != null && frameTimeP99Ms > 0f) 1000f / frameTimeP99Ms else null

        private const val NA = "n/a"

        /**
         * @param driverBadge the active driver's badge from the driver registry, which is authoritative for the label
         *   (a bundled driver whose digest is not pinned yet reads "Hash pending pin", never Verified); null falls back
         *   to the status string in the snapshot. A snapshot with an empty status names a driver the app did not
         *   select (the device's own), which gets no label at all.
         */
        fun from(snapshot: TelemetrySnapshot?, lastError: String?, driverBadge: DriverBadgeKind?): HudModel {
            val measured = snapshot?.isOnDeviceMeasured == true
            val badge = HudBadge(if (measured) ON_DEVICE else SIMULATED, measured)
            if (snapshot == null) return HudModel(badge, emptyList(), emptyList(), lastError ?: "Waiting for telemetry\u2026")
            val low = onePercentLowFps(snapshot.frameTimeP99Ms)?.let(::f1) ?: "n/a"
            val tier = snapshot.thermalTier
            val driverLabel = if (snapshot.driverStatus.isEmpty()) "" else driverBadge?.label ?: snapshot.driverStatus
            val pills = listOf(
                HudPill("FPS", f1(snapshot.fps)),
                HudPill("1% LOW", low),
                HudPill("THERMAL", "${tier.label} T${tier.code}"),
                HudPill(if (snapshot.tuDebugSysmem) "SYSMEM" else "GMEM", if (snapshot.tuDebugSysmem) "TU_DEBUG=sysmem" else "default"),
            )
            val details = buildList {
                add(
                    HudDetail(
                        "Frame time p95 / p99",
                        if (snapshot.frameTimeP95Ms == null || snapshot.frameTimeP99Ms == null) NA else "${f1(snapshot.frameTimeP95Ms)} / ${f1(snapshot.frameTimeP99Ms)} ms",
                    ),
                )
                add(HudDetail("ADPF target / actual", "${snapshot.adpfTargetFps} / ${f1(snapshot.fps)} FPS"))
                add(HudDetail("Thermal headroom", snapshot.thermalHeadroom?.let { String.format(Locale.ROOT, "%.2f", it) } ?: NA))
                add(HudDetail("Shader stalls", snapshot.shaderCompileStallsTotal?.toString() ?: NA))
                add(HudDetail("Pipeline cache hit", snapshot.pipelineCacheHitRate?.let { String.format(Locale.ROOT, "%.1f%%", it * 100) } ?: NA))
                add(HudDetail("Audio underruns", if (snapshot.audioUnderrunsTotal == null) NA else "${snapshot.audioUnderrunsTotal} ${snapshot.audioMode}".trim()))
                add(HudDetail("Driver", if (driverLabel.isEmpty()) snapshot.driverName else "${snapshot.driverName}, $driverLabel"))
                add(HudDetail("Page size", "${snapshot.hostPageSizeBytes} B"))
                if (snapshot.flags != 0) {
                    val active = buildList {
                        if (snapshot.thermalModeFlag) add("thermal mode")
                        if (snapshot.sysmemFallbackFlag) add("sysmem")
                        if (snapshot.hudOnFlag) add("HUD")
                    }
                    add(HudDetail("Flags", String.format(Locale.ROOT, "0x%02X %s", snapshot.flags, active.joinToString(", ")).trim()))
                }
            }
            return HudModel(badge, pills, details, null)
        }
    }
}
