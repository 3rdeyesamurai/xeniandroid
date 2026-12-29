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
import com.xenia.fold7.ui.components.CollapsibleSection
import com.xenia.fold7.ui.components.LabeledSwitch
import com.xenia.fold7.ui.components.SectionCard
import com.xenia.fold7.ui.components.XeniaDialog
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
    onSustained30: (Boolean) -> Unit,
    onConfirmSustained30: () -> Unit,
    onCancelSustained30: () -> Unit,
    modifier: Modifier = Modifier,
    nativeRuntime: NativeRuntimeDiagnostics? = null,
    nativeLive: RuntimeLiveDiagnostics = RuntimeLiveDiagnostics(),
    onExportDiagnostics: () -> Unit = {},
    onOpenLicenses: () -> Unit = {},
) {
    val t = LocalDesignTokens.current
    Column(
        modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(t.spacing.md.dp),
        verticalArrangement = Arrangement.spacedBy(t.spacing.md.dp),
    ) {
        Text("Thermal", style = MaterialTheme.typography.headlineMedium, color = MaterialTheme.colorScheme.onBackground)
        CollapsibleSection(
            "Thermal governor",
            initiallyExpanded = true,
            summary = (if (thermal.thermalModeEnabled) "Thermal Mode on" else "Thermal Mode off (Standard)") +
                if (thermal.sustained30Enabled) " \u00b7 Sustained 30 on" else "",
        ) {
            LabeledSwitch(
                label = "Thermal Mode",
                description = if (thermal.thermalModeEnabled) {
                    "On: games are held to 30 or 20 FPS when the phone gets warm, to run a little cooler."
                } else {
                    "Off (default): games keep their own frame rate. Android still slows the phone when it gets hot."
                },
                checked = thermal.thermalModeEnabled,
                onCheckedChange = onThermalMode,
            )
            if (thermal.pendingUntilSession) {
                Text("Saved. It will apply when a game session starts.", color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            LabeledSwitch(
                label = "Sustained 30 FPS",
                description = if (thermal.sustained30Enabled) {
                    "On: Thermal Mode does not lower its frame cap below 30 FPS when the phone gets warm. Android's own thermal " +
                        "limits still apply, so 30 FPS is not guaranteed."
                } else {
                    "Off (default): Thermal Mode may lower its frame cap to 20 FPS when the phone gets warm."
                },
                checked = thermal.sustained30Enabled,
                onCheckedChange = onSustained30,
            )
            if (thermal.floorPendingUntilRuntime) {
                Text("Saved. It will apply when the emulator runtime starts.", color = MaterialTheme.colorScheme.onSurfaceVariant)
            } else if (thermal.floorRejected) {
                Text(
                    "Saved, but the runtime did not accept it (${thermal.lastFloorStatus?.name}). It is applied again at the next start.",
                    color = MaterialTheme.colorScheme.error,
                )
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
        CollapsibleSection(
            "Display",
            summary = "Flex split ${if (flexSplitEnabled) "on" else "off"} \u00b7 HUD ${if (hudEnabled) "on" else "off"}",
        ) {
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
        CollapsibleSection("About", summary = "Open-source licences") {
            Text(
                "This app is built on open-source software, including Xenia, Mesa Turnip and libadrenotools.",
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            OutlinedButton(onClick = onOpenLicenses) { Text("Open-source licences") }
        }
    }
    if (thermal.sustained30ConfirmPending) {
        XeniaDialog(
            title = "Turn on Sustained 30 FPS?",
            confirmLabel = "Turn on",
            dismissLabel = "Cancel",
            onConfirm = onConfirmSustained30,
            onDismiss = onCancelSustained30,
        ) {
            Text(SUSTAINED_30_WARNING, color = MaterialTheme.colorScheme.onSurface)
        }
    }
}

/** ADR-0013 decision 5.1, verbatim. */
internal const val SUSTAINED_30_WARNING =
    "Keeps the app from lowering its frame cap below 30 FPS when the phone gets warm. The phone will run hotter. Android " +
        "still slows the processor when it gets hot, and this app cannot change that, so some games will still drop below 30 FPS."

/** Live Kotlin -> JNI -> Rust proof (M0). Every value is read from native code; nothing here is simulated. */
@Composable
private fun NativeRuntimeCard(diagnostics: NativeRuntimeDiagnostics?, live: RuntimeLiveDiagnostics, onExport: () -> Unit) {
    val onSurface = MaterialTheme.colorScheme.onSurface
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    val summary = when (diagnostics) {
        null -> "Checking\u2026"
        is NativeRuntimeDiagnostics.Unavailable -> "Not linked"
        is NativeRuntimeDiagnostics.Linked -> when (val n = diagnostics.warnings.size) {
            0 -> "Linked"
            1 -> "Linked \u00b7 1 warning"
            else -> "Linked \u00b7 $n warnings"
        }
    }
    CollapsibleSection("Native runtime", summary = summary) {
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
