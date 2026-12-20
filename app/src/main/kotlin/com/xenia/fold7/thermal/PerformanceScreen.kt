package com.xenia.fold7.thermal

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.xenia.fold7.nativebridge.NativeRuntimeDiagnostics
import com.xenia.fold7.nativebridge.RuntimeLiveDiagnostics
import com.xenia.fold7.ui.components.LabeledSwitch
import com.xenia.fold7.ui.components.SectionCard
import com.xenia.fold7.ui.theme.LocalDesignTokens

@Composable
fun PerformanceScreen(
    thermal: ThermalUiState,
    hudEnabled: Boolean,
    flexSplitEnabled: Boolean,
    onThermalMode: (Boolean) -> Unit,
    onDismissGuidance: (dontShowAgain: Boolean) -> Unit,
    onReenableGuidance: () -> Unit,
    onHudChange: (Boolean) -> Unit,
    onFlexSplitChange: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
    nativeRuntime: NativeRuntimeDiagnostics? = null,
    nativeLive: RuntimeLiveDiagnostics = RuntimeLiveDiagnostics(),
    onExportDiagnostics: () -> Unit = {},
) {
    val t = LocalDesignTokens.current
    Column(
        modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(t.spacing.md.dp),
        verticalArrangement = Arrangement.spacedBy(t.spacing.md.dp),
    ) {
        Text("Thermal", style = MaterialTheme.typography.headlineMedium, color = MaterialTheme.colorScheme.onBackground)
        SectionCard("Thermal governor") {
            LabeledSwitch(
                label = "Thermal Mode",
                description = if (thermal.thermalModeEnabled) {
                    "On: the thermal ladder engages earlier and the frame-rate target is capped for long sessions."
                } else {
                    "Off: Standard. The governor still protects the device."
                },
                checked = thermal.thermalModeEnabled,
                onCheckedChange = onThermalMode,
            )
            if (thermal.pendingUntilSession) {
                Text("Saved. It will apply when a game session starts.", color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        if (thermal.showGuidance) {
            SectionCard(thermal.guidance.title) {
                Text(thermal.guidance.body, color = MaterialTheme.colorScheme.onSurface)
                Row(horizontalArrangement = Arrangement.spacedBy(t.spacing.sm.dp)) {
                    Button(onClick = { onDismissGuidance(false) }) { Text("Dismiss") }
                    OutlinedButton(onClick = { onDismissGuidance(true) }) { Text("Don't show again") }
                }
            }
        } else if (thermal.guidanceDontShowAgain) {
            OutlinedButton(onClick = onReenableGuidance) { Text("Show charging-heat guidance again") }
        }
        SectionCard("Display") {
            LabeledSwitch(
                label = "Flex split",
                description = "When half-folded, play on the upper half and show controls and HUD below.",
                checked = flexSplitEnabled,
                onCheckedChange = onFlexSplitChange,
            )
            LabeledSwitch(
                label = "Telemetry HUD",
                description = "Off by default. Shows FPS, frame times, thermal state and driver status.",
                checked = hudEnabled,
                onCheckedChange = onHudChange,
            )
        }
        NativeRuntimeCard(nativeRuntime, nativeLive, onExportDiagnostics)
    }
}

/** Live Kotlin -> JNI -> Rust proof (M0). Every value is read from native code; nothing here is simulated. */
@Composable
private fun NativeRuntimeCard(diagnostics: NativeRuntimeDiagnostics?, live: RuntimeLiveDiagnostics, onExport: () -> Unit) {
    val onSurface = MaterialTheme.colorScheme.onSurface
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    SectionCard("Native runtime") {
        when (diagnostics) {
            null -> Text("Checking native runtime\u2026", color = muted)
            is NativeRuntimeDiagnostics.Unavailable -> {
                Text("Native runtime not linked", color = MaterialTheme.colorScheme.error)
                Text(diagnostics.reason, color = muted)
            }
            is NativeRuntimeDiagnostics.Linked -> {
                Text("Linked: Kotlin \u2192 JNI \u2192 Rust", color = onSurface)
                Text(diagnostics.banner, style = com.xenia.fold7.ui.theme.MonoStyle, color = onSurface)
                Text("Host page size: ${diagnostics.hostPageSizeBytes} B (${diagnostics.hostPageSizeBytes / 1024} KiB)", color = onSurface)
                Text("Telemetry ring header: ${diagnostics.telemetryHeaderSizeBytes} B", color = onSurface)
                Text("Telemetry slot: ${diagnostics.telemetrySlotSizeBytes} B", color = onSurface)
                diagnostics.warnings.forEach { Text("Warning: $it", color = MaterialTheme.colorScheme.error) }
            }
        }
        Text(live.runtimeState, color = onSurface)
        Text(live.adpf, color = onSurface)
        Text(live.audio, color = muted)
        OutlinedButton(onClick = onExport) { Text("Export diagnostics ZIP") }
        live.lastExport?.let { Text(it, color = muted) }
    }
}
