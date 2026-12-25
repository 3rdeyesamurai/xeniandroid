package com.xenia.fold7.ui.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.xenia.fold7.ui.theme.GlassTone
import com.xenia.fold7.ui.theme.LocalDesignTokens

/**
 * Window-pixel y where the Flex controls band starts (below the 32 dp safe band and 8 dp clearance), or null when the
 * window is not split. Dialogs open below it so no text or control is ever drawn over the fold (HANDOFF answer 4).
 */
val LocalControlsBandTopPx = staticCompositionLocalOf<Int?> { null }

/**
 * Modal dialog: centred normally, bottom-aligned inside the lower band in Flex. Focus is trapped by the dialog window.
 * A null [dismissLabel] leaves only the confirm button; back and outside taps still call [onDismiss].
 */
@Composable
fun XeniaDialog(
    title: String,
    confirmLabel: String,
    dismissLabel: String?,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
    confirmEnabled: Boolean = true,
    content: @Composable ColumnScope.() -> Unit,
) {
    val t = LocalDesignTokens.current
    val controlsTop = LocalControlsBandTopPx.current
    val topPadding = with(LocalDensity.current) { (controlsTop ?: 0).toDp() }
    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        Box(
            Modifier.fillMaxSize().padding(top = topPadding).padding(t.spacing.md.dp),
            contentAlignment = if (controlsTop != null) Alignment.BottomCenter else Alignment.Center,
        ) {
            GlassPanel(
                modifier.sizeIn(maxWidth = 560.dp).fillMaxWidth(),
                shape = RoundedCornerShape(t.radius.lg.dp),
                tone = GlassTone.Overlay,
            ) {
                Column(Modifier.padding(t.spacing.lg.dp), verticalArrangement = Arrangement.spacedBy(t.spacing.md.dp)) {
                    Text(title, style = MaterialTheme.typography.titleLarge, color = MaterialTheme.colorScheme.onSurface)
                    content()
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(t.spacing.sm.dp, Alignment.End)) {
                        if (dismissLabel != null) {
                            OutlinedButton(onClick = onDismiss, modifier = Modifier.sizeIn(minHeight = t.minTouchTargetDp.dp)) { Text(dismissLabel) }
                        }
                        Button(
                            onClick = onConfirm,
                            enabled = confirmEnabled,
                            modifier = Modifier.sizeIn(minHeight = t.minTouchTargetDp.dp),
                        ) { Text(confirmLabel) }
                    }
                }
            }
        }
    }
}
