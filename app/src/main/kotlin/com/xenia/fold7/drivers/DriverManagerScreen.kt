package com.xenia.fold7.drivers

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.xenia.fold7.ui.components.CollapsibleSection
import com.xenia.fold7.ui.components.DriverStatusBadge
import com.xenia.fold7.ui.components.neonGlow
import com.xenia.fold7.ui.components.XeniaDialog
import com.xenia.fold7.ui.components.LabeledSwitch
import com.xenia.fold7.ui.components.SectionCard
import com.xenia.fold7.ui.theme.LocalDesignTokens
import com.xenia.fold7.ui.theme.MonoStyle

@Composable
fun DriverManagerScreen(
    state: DriverManagerUiState,
    onImport: (expectedSha: String) -> Unit,
    onUse: (String) -> Unit,
    onConfirmUnverified: () -> Unit,
    onCancelUnverified: () -> Unit,
    onDelete: (String) -> Unit,
    onRollback: () -> Unit,
    onSysmemChange: (Boolean) -> Unit,
    onMessageShown: () -> Unit,
    onUseDeviceDriver: () -> Unit,
    onRestartNow: () -> Unit,
    onDismissRestart: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val t = LocalDesignTokens.current
    val registry = state.registry
    val snackbar = remember { SnackbarHostState() }
    var expectedSha by remember { mutableStateOf("") }
    LaunchedEffect(state.message) {
        state.message?.let {
            snackbar.showSnackbar(it)
            onMessageShown()
        }
    }
    Column(modifier.fillMaxSize().padding(t.spacing.md.dp)) {
        LazyColumn(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(t.spacing.md.dp)) {
            // Keyed so each section keeps its saved state when the manifest-error row comes and goes. The "section:" and
            // "driver:" prefixes keep section keys and driver ids apart.
            item(key = "section:heading") { Text("Driver manager", style = MaterialTheme.typography.headlineMedium, color = MaterialTheme.colorScheme.onBackground) }
            if (state.manifestError != null) {
                item(key = "section:manifest-error") { Text("Driver manifest problem: ${state.manifestError}", color = MaterialTheme.colorScheme.error) }
            }
            item(key = "section:driver-in-use") {
                CollapsibleSection("Vulkan driver in use", summary = inUseSummary(state)) {
                    DriverInUse(state, onRestartNow)
                }
            }
            item(key = "section:device-driver") {
                val selected = state.selectedDriverId == null
                SectionCard("Device driver", Modifier.neonGlow(active = selected, cornerRadius = t.radius.md.dp)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(t.spacing.sm.dp)) {
                        if (selected) Text("Selected", color = MaterialTheme.colorScheme.primary)
                        if (state.sessionDriverId == null) Text("In use", color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    Text(
                        "This phone's own Vulkan driver. Always available; nothing is loaded into the app.",
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Button(onClick = onUseDeviceDriver, enabled = !selected) { Text("Use (restarts the app)") }
                }
            }
            item(key = "section:gpu-fallback") {
                CollapsibleSection("GPU fallback", summary = if (registry.sysmemFallback) "Sysmem fallback on" else "Sysmem fallback off") {
                    LabeledSwitch(
                        label = "TU_DEBUG=sysmem fallback",
                        description = "Bypass GMEM rendering if you see Adreno 830 glitches. Applied the next time the app starts.",
                        checked = registry.sysmemFallback,
                        onCheckedChange = onSysmemChange,
                    )
                }
            }
            item(key = "section:import") {
                CollapsibleSection(
                    "Import",
                    initiallyExpanded = true,
                    summary = if (state.importInProgress) "Verifying\u2026" else "Import a driver ZIP",
                ) {
                    OutlinedTextField(
                        value = expectedSha,
                        onValueChange = { expectedSha = it },
                        label = { Text("Expected SHA-256 (optional)") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Button(onClick = { onImport(expectedSha) }, enabled = !state.importInProgress) {
                        Text(if (state.importInProgress) "Verifying\u2026" else "Import driver ZIP")
                    }
                }
            }
            item(key = "section:rollback") {
                val canRollBack = registry.lastKnownGoodId != null && registry.lastKnownGoodId != registry.activeId
                CollapsibleSection("Rollback", summary = if (canRollBack) "Known-good driver available" else "Nothing to roll back to") {
                    val last = registry.lastRollback
                    if (last != null) {
                        Text("Last event: ${last.summary}", color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    OutlinedButton(onClick = onRollback, enabled = canRollBack) { Text("Roll back to last known-good") }
                }
            }
            items(registry.drivers, key = { "driver:${it.driverId}" }) { d ->
                val blocked = DriverBadgeKind.of(d).isBlocked
                val selected = d.driverId == state.selectedDriverId
                SectionCard(d.displayName, Modifier.neonGlow(active = selected, cornerRadius = t.radius.md.dp)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(t.spacing.sm.dp)) {
                        DriverStatusBadge(DriverBadgeKind.of(d))
                        if (d.isBundled) Text("Bundled", color = MaterialTheme.colorScheme.onSurfaceVariant)
                        if (selected) Text("Selected", color = MaterialTheme.colorScheme.primary)
                        if (d.driverId == state.sessionDriverId) Text("In use", color = MaterialTheme.colorScheme.onSurfaceVariant)
                        if (d.driverId == registry.lastKnownGoodId) Text("Known-good", color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    Text(
                        "SHA-256 " + if (d.sha256Hex.isBlank()) "not pinned" else d.sha256Hex.take(16) + "\u2026",
                        style = MonoStyle,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    if (blocked) {
                        Text(
                            "Blocked: this driver's SHA-256 does not match, so it is never loaded.",
                            color = MaterialTheme.colorScheme.error,
                        )
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(t.spacing.sm.dp)) {
                        Button(onClick = { onUse(d.driverId) }, enabled = !blocked && !selected) { Text("Use (restarts the app)") }
                        if (!d.isBundled) OutlinedButton(onClick = { onDelete(d.driverId) }) { Text("Delete") }
                    }
                }
            }
        }
        // Below the list, not in it: a result has to be readable wherever the list is scrolled.
        SnackbarHost(snackbar)
    }
    state.pendingConfirmation?.let { pending ->
        XeniaDialog(
            title = "Use an unverified driver?",
            confirmLabel = "Use unverified driver",
            dismissLabel = "Cancel",
            onConfirm = onConfirmUnverified,
            onDismiss = onCancelUnverified,
        ) {
            DriverStatusBadge(pending.kind)
            Text(
                if (pending.kind == DriverBadgeKind.PendingPin) {
                    "${pending.displayName} is the bundled build and its digest is not pinned yet, so it cannot be verified " +
                        "and is not claimed as Verified."
                } else {
                    "${pending.displayName} is not in the known-good manifest, so its contents are not verified."
                },
                color = MaterialTheme.colorScheme.onSurface,
            )
            if (pending.sha256Hex.isNotBlank()) {
                Text("SHA-256 ${pending.sha256Hex}", style = MonoStyle, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            Text("$UNVERIFIED_DRIVER_WARNING $UNVERIFIED_DRIVER_ACCESS_WARNING", color = MaterialTheme.colorScheme.onSurface)
            Text(
                "It is loaded when the app restarts. If it does not load, the app uses the device's own driver and says why.",
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
    if (state.restartPromptVisible) {
        val rejected = state.restartReason == RestartReason.RejectedDriverMapped
        XeniaDialog(
            title = if (rejected) "Restart to unload the rejected driver?" else "Restart to change the driver?",
            confirmLabel = "Restart now",
            dismissLabel = "Later",
            onConfirm = onRestartNow,
            onDismiss = onDismissRestart,
            confirmEnabled = !state.savingSelection,
        ) {
            if (rejected) {
                state.fallbackMessage?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                Text(REJECTED_DRIVER_RESTART_EXPLANATION, color = MaterialTheme.colorScheme.onSurface)
            } else {
                Text(RESTART_EXPLANATION, color = MaterialTheme.colorScheme.onSurface)
            }
            Text("Restarting stops any game that is running.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

private fun inUseSummary(state: DriverManagerUiState): String {
    val inUse = when {
        state.turnipActive -> "Turnip active \u00b7 ${state.probe?.driverName}"
        state.fallbackMessage != null -> "Driver not loaded \u00b7 device driver in use"
        state.probe?.reportsDriver == true -> state.probe.driverName
        else -> "This device's own Vulkan driver"
    }
    return if (state.needsRestart) "$inUse \u00b7 restart to apply your choice" else inUse
}

@Composable
private fun DriverInUse(state: DriverManagerUiState, onRestartNow: () -> Unit) {
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    val probe = state.probe?.takeIf { it.reportsDriver }
    if (state.turnipActive) Text("Turnip active", style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary)
    if (probe != null) {
        Text("Driver: ${probe.driverName}", color = MaterialTheme.colorScheme.onSurface)
        if (probe.driverInfo.isNotBlank()) Text("Version: ${probe.driverInfo}", color = MaterialTheme.colorScheme.onSurface)
        Text(
            "Vulkan ${probe.apiVersionText}" + (if (probe.deviceName.isNotBlank()) " \u00b7 ${probe.deviceName}" else "") +
                " \u00b7 driverID ${probe.driverId}",
            style = MonoStyle,
            color = muted,
        )
        if (!state.turnipActive && probe.customRequested != null) {
            Text("Turnip is not active: this is the driver that answered the check.", color = MaterialTheme.colorScheme.error)
        }
    } else {
        Text(
            "This device's own Vulkan driver. The driver check runs only at start-up when a custom driver is selected.",
            color = muted,
        )
    }
    state.fallbackMessage?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    state.notVerifiedReason?.let { Text(it, color = MaterialTheme.colorScheme.error) }
    if (state.needsRestart) {
        Text("Your driver choice applies after the app restarts.", color = MaterialTheme.colorScheme.onSurface)
        Button(onClick = onRestartNow, enabled = !state.savingSelection) {
            Text(if (state.savingSelection) "Saving\u2026" else "Restart now")
        }
    }
    Text(RESTART_EXPLANATION, color = muted)
}

/** ADR-0013 decision 4.5, verbatim. */
internal const val UNVERIFIED_DRIVER_WARNING =
    "This driver was not checked by the app's authors. It runs as native code inside the app. Only use drivers from sources you trust."

internal const val UNVERIFIED_DRIVER_ACCESS_WARNING = "It can read and change your game library and save data."

internal const val RESTART_EXPLANATION =
    "A driver change applies after an app restart: Android keeps one Vulkan driver per app process, so the driver is " +
        "loaded and checked when the app starts, before any game."

internal const val REJECTED_DRIVER_RESTART_EXPLANATION =
    "The rejected driver's code is still loaded in this session. Restart so the app starts clean with the device's own driver."
