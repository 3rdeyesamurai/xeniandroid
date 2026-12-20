package com.xenia.fold7.input

import android.view.KeyEvent
import androidx.compose.foundation.focusable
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
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.nativeKeyCode
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.xenia.fold7.ui.components.LabeledSwitch
import com.xenia.fold7.ui.components.SectionCard
import com.xenia.fold7.ui.theme.LocalDesignTokens

@Composable
fun ControllerScreen(
    state: ControllerMapperUiState,
    onRemap: (XInputButton) -> Unit,
    onCancel: () -> Unit,
    onKeyCaptured: (Int) -> Boolean,
    onSwap: () -> Unit,
    onResetButton: (XInputButton) -> Unit,
    onResetAll: () -> Unit,
    onDeadzones: (left: Float, right: Float, trigger: Float) -> Unit,
    onPauseOnDisconnect: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    val t = LocalDesignTokens.current
    LazyColumn(modifier.fillMaxSize().padding(t.spacing.md.dp), verticalArrangement = Arrangement.spacedBy(t.spacing.md.dp)) {
        item { Text("Controller", style = MaterialTheme.typography.headlineMedium, color = MaterialTheme.colorScheme.onBackground) }
        item {
            SectionCard("Connected controllers") {
                if (state.gamepads.isEmpty()) {
                    Text("None detected. Connect a gamepad over USB-C or Bluetooth.", color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                state.gamepads.forEach { Text(it.name, color = MaterialTheme.colorScheme.onSurface) }
                LabeledSwitch(
                    label = "Pause when a controller disconnects",
                    description = "Otherwise inputs neutralize and a toast appears.",
                    checked = state.pauseOnDisconnect,
                    onCheckedChange = onPauseOnDisconnect,
                )
            }
        }
        state.listeningFor?.let { target ->
            item { KeyCapturePanel(target, state.pendingConflict, onCancel, onKeyCaptured, onSwap) }
        }
        item {
            SectionCard("Deadzones") {
                DeadzoneSlider("Left stick", state.deadzones.leftStick) { onDeadzones(it, state.deadzones.rightStick, state.deadzones.trigger) }
                DeadzoneSlider("Right stick", state.deadzones.rightStick) { onDeadzones(state.deadzones.leftStick, it, state.deadzones.trigger) }
                DeadzoneSlider("Triggers", state.deadzones.trigger) { onDeadzones(state.deadzones.leftStick, state.deadzones.rightStick, it) }
            }
        }
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(t.spacing.sm.dp)) {
                OutlinedButton(onClick = onResetAll) { Text("Reset everything to default") }
            }
        }
        items(XInputButton.entries, key = { it.name }) { button ->
            val keyCode = state.mapping.keyCodeFor(button)
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(t.spacing.sm.dp)) {
                Column(Modifier.weight(1f)) {
                    Text(button.label, color = MaterialTheme.colorScheme.onSurface)
                    Text(KeyEvent.keyCodeToString(keyCode), color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                Button(onClick = { onRemap(button) }) { Text("Remap") }
                OutlinedButton(onClick = { onResetButton(button) }, enabled = keyCode != button.defaultKeyCode) { Text("Reset") }
            }
        }
    }
}

@Composable
private fun DeadzoneSlider(label: String, value: Float, onChange: (Float) -> Unit) {
    Column {
        Text("$label: ${(value * 100).toInt()}%", color = MaterialTheme.colorScheme.onSurface)
        Slider(
            value = value,
            onValueChange = onChange,
            valueRange = DeadzoneConfig.RANGE,
            modifier = Modifier.semantics { contentDescription = "$label deadzone" },
        )
    }
}

@Composable
private fun KeyCapturePanel(
    target: XInputButton,
    conflict: PendingConflict?,
    onCancel: () -> Unit,
    onKeyCaptured: (Int) -> Boolean,
    onSwap: () -> Unit,
) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(target) { runCatching { focus.requestFocus() } }
    SectionCard("Press a button for ${target.label}") {
        Column(
            Modifier
                .focusRequester(focus)
                .focusable()
                .onPreviewKeyEvent { ev ->
                    if (ev.type == KeyEventType.KeyDown) onKeyCaptured(ev.key.nativeKeyCode) else false
                },
        ) {
            Text("Waiting for a controller button\u2026", color = MaterialTheme.colorScheme.onSurfaceVariant)
            if (conflict != null) {
                Text(
                    "${KeyEvent.keyCodeToString(conflict.keyCode)} is already used by ${conflict.existing.label}.",
                    color = MaterialTheme.colorScheme.error,
                )
                Button(onClick = onSwap) { Text("Swap with ${conflict.existing.label}") }
            }
            OutlinedButton(onClick = onCancel) { Text("Cancel") }
        }
    }
}
