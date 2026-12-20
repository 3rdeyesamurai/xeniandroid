package com.xenia.fold7.telemetry

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.xenia.fold7.ui.theme.LocalDesignTokens
import com.xenia.fold7.ui.theme.MonoStyle

/** Optional telemetry HUD (FR-TEL-3). Thermal state is always spelled out (FR-THM-6), never color-only. */
@Composable
fun HudOverlay(state: HudUiState, modifier: Modifier = Modifier) {
    val t = LocalDesignTokens.current
    val s = state.snapshot
    Column(
        modifier
            .background(Color(t.colors.surface).copy(alpha = 0.92f), RoundedCornerShape(t.radius.sm.dp))
            .padding(t.spacing.sm.dp)
            .semantics { contentDescription = "Telemetry HUD" },
    ) {
        if (s == null) {
            Text(state.lastError ?: "Waiting for telemetry\u2026", style = MonoStyle, color = MaterialTheme.colorScheme.onSurfaceVariant)
            return@Column
        }
        val line = MonoStyle.copy(fontSize = t.type.monoSp.sp)
        val onSurface = MaterialTheme.colorScheme.onSurface
        Text(if (s.isOnDeviceMeasured) "ON-DEVICE" else "SIMULATED DATA (host)", style = line, color = MaterialTheme.colorScheme.primary)
        Text("FPS %.1f  frame %.1f ms".format(java.util.Locale.ROOT, s.fps, s.frameTimeMs), style = line, color = onSurface)
        Text("p95 %.1f ms  p99 %.1f ms".format(java.util.Locale.ROOT, s.frameTimeP95Ms, s.frameTimeP99Ms), style = line, color = onSurface)
        Text("Thermal: ${s.thermalTier.label}  headroom %.2f".format(java.util.Locale.ROOT, s.thermalHeadroom), style = line, color = onSurface)
        Text("ADPF target ${s.adpfTargetFps} fps (actual %.1f)".format(java.util.Locale.ROOT, s.fps), style = line, color = onSurface)
        Text("Shader stalls ${s.shaderCompileStallsTotal}  cache hit %.1f%%".format(java.util.Locale.ROOT, s.pipelineCacheHitRate * 100), style = line, color = onSurface)
        Text("Audio underruns ${s.audioUnderrunsTotal}  ${s.audioMode}", style = line, color = onSurface)
        Text("Driver ${s.driverName} [${s.driverStatus}]${if (s.tuDebugSysmem) " sysmem" else ""}", style = line, color = onSurface)
        Text("Page size ${s.hostPageSizeBytes} B", style = line, color = onSurface)
        if (s.flags != 0) {
            val active = buildList {
                if (s.thermalModeFlag) add("thermal mode")
                if (s.sysmemFallbackFlag) add("sysmem")
                if (s.hudOnFlag) add("HUD")
            }
            Text("Flags 0x%02X %s".format(java.util.Locale.ROOT, s.flags, active.joinToString(", ")).trim(), style = line, color = onSurface)
        }
    }
}
