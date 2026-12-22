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
import com.xenia.fold7.ui.components.DriverStatusBadge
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
            item { Text("Driver manager", style = MaterialTheme.typography.headlineMedium, color = MaterialTheme.colorScheme.onBackground) }
            if (state.manifestError != null) {
                item { Text("Driver manifest problem: ${state.manifestError}", color = MaterialTheme.colorScheme.error) }
            }
            item {
                SectionCard("Vulkan driver in use") {
                    Text(
                        "Titles run on this device's own Vulkan driver unless a driver below loads. A Turnip package is a " +
                            "driver module for a hooked Vulkan loader, which this build does not include, so " +
                            "\"Use and test\" refuses it and says why.",
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            item {
                SectionCard("GPU fallback") {
                    LabeledSwitch(
                        label = "TU_DEBUG=sysmem fallback",
                        description = "Bypass GMEM rendering if you see Adreno 830 glitches. Applied the next time the app starts.",
                        checked = registry.sysmemFallback,
                        onCheckedChange = onSysmemChange,
                    )
                }
            }
            item {
                SectionCard("Import") {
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
            item {
                SectionCard("Rollback") {
                    val last = registry.lastRollback
                    if (last != null) {
                        Text("Last event: ${last.fromDriverId} \u2192 ${last.toDriverId ?: "none"} (${last.reason})", color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    OutlinedButton(
                        onClick = onRollback,
                        enabled = registry.lastKnownGoodId != null && registry.lastKnownGoodId != registry.activeId,
                    ) { Text("Roll back to last known-good") }
                }
            }
            items(registry.drivers, key = { it.driverId }) { d ->
                val blocked = DriverBadgeKind.of(d).isBlocked
                SectionCard(d.displayName) {
                    Row(horizontalArrangement = Arrangement.spacedBy(t.spacing.sm.dp)) {
                        DriverStatusBadge(DriverBadgeKind.of(d))
                        if (d.isBundled) Text("Bundled", color = MaterialTheme.colorScheme.onSurfaceVariant)
                        if (d.driverId == registry.activeId) Text("Selected", color = MaterialTheme.colorScheme.primary)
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
                        Button(onClick = { onUse(d.driverId) }, enabled = !blocked) { Text("Use and test") }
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
            Text(
                "A bad GPU driver can crash the game. If it fails to start, Xenia rolls back to the last known-good driver.",
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}
