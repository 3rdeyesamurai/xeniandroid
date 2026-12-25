package com.xenia.fold7.about

import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.animateScrollBy
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import com.xenia.fold7.ui.components.XeniaDialog
import com.xenia.fold7.ui.theme.LocalDesignTokens
import com.xenia.fold7.ui.theme.MonoStyle
import com.xenia.fold7.ui.theme.xeniaFocusRing
import kotlinx.coroutines.launch

/**
 * The packaged third-party notices in a scrollable monospace pane. The pane takes D-pad focus: up and down scroll it, and
 * once it reaches an end the key moves focus on to the Close button.
 */
@Composable
fun LicensesDialog(state: LicensesUiState, onClose: () -> Unit) {
    if (!state.visible) return
    val t = LocalDesignTokens.current
    XeniaDialog(
        title = "Open-source licences",
        confirmLabel = "Close",
        dismissLabel = null,
        onConfirm = onClose,
        onDismiss = onClose,
    ) {
        when {
            state.loading -> Text("Loading\u2026", color = MaterialTheme.colorScheme.onSurfaceVariant)
            state.error != null -> Text(state.error, color = MaterialTheme.colorScheme.error)
            state.text != null -> {
                val scroll = rememberScrollState()
                val scope = rememberCoroutineScope()
                val step = with(LocalDensity.current) { 96.dp.toPx() }
                Box(
                    Modifier
                        .fillMaxWidth()
                        .heightIn(max = 420.dp)
                        .xeniaFocusRing(cornerRadius = t.radius.sm.dp, inset = true)
                        .onPreviewKeyEvent { e ->
                            if (e.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                            val delta = when (e.key) {
                                Key.DirectionDown -> step
                                Key.DirectionUp -> -step
                                Key.PageDown -> step * 4
                                Key.PageUp -> -step * 4
                                else -> return@onPreviewKeyEvent false
                            }
                            val canMove = if (delta > 0) scroll.canScrollForward else scroll.canScrollBackward
                            if (canMove) scope.launch { scroll.animateScrollBy(delta) }
                            canMove
                        }
                        .focusable()
                        .verticalScroll(scroll),
                ) {
                    Text(
                        state.text,
                        style = MonoStyle.copy(fontSize = MaterialTheme.typography.bodySmall.fontSize),
                        color = MaterialTheme.colorScheme.onSurface,
                        modifier = Modifier.padding(t.spacing.sm.dp),
                    )
                }
            }
        }
    }
}
