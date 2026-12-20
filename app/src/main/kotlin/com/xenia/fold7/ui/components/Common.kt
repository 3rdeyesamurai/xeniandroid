package com.xenia.fold7.ui.components

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import com.xenia.fold7.nativebridge.DriverVerifyStatus
import com.xenia.fold7.ui.theme.LocalDesignTokens

@Composable
fun SectionCard(title: String, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val t = LocalDesignTokens.current
    Card(
        modifier = modifier.fillMaxWidth(),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surface),
        shape = RoundedCornerShape(t.radius.md.dp),
    ) {
        Column(Modifier.padding(t.spacing.md.dp), verticalArrangement = Arrangement.spacedBy(t.spacing.sm.dp)) {
            Text(title, style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.onSurface)
            content()
        }
    }
}

/** Whole row is the touch target (>= min touch size) and exposes switch semantics to TalkBack. */
@Composable
fun LabeledSwitch(
    label: String,
    description: String?,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    val t = LocalDesignTokens.current
    Row(
        modifier = modifier
            .fillMaxWidth()
            .defaultMinSize(minHeight = t.minTouchTargetDp.dp)
            .toggleable(value = checked, role = Role.Switch, onValueChange = onCheckedChange)
            .padding(vertical = t.spacing.xs.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(label, style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurface)
            if (description != null) {
                Text(description, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        Spacer(Modifier.width(t.spacing.md.dp))
        Switch(checked = checked, onCheckedChange = null)
    }
}

/** Verified / Unverified / Mismatch badge. Meaning is carried by the text and symbol, never by color alone. */
@Composable
fun DriverStatusBadge(status: DriverVerifyStatus, modifier: Modifier = Modifier) {
    val t = LocalDesignTokens.current
    val (symbol, label, color) = when (status) {
        DriverVerifyStatus.Verified -> Triple("\u2713", "Verified", t.colors.statusVerified)
        DriverVerifyStatus.Unverified -> Triple("?", "Unverified", t.colors.statusUnverified)
        DriverVerifyStatus.Mismatch -> Triple("\u2715", "Mismatch (blocked)", t.colors.statusMismatch)
    }
    Surface(
        modifier = modifier,
        shape = RoundedCornerShape(t.radius.sm.dp),
        color = Color(t.colors.surfaceVariant),
        border = BorderStroke(1.dp, Color(color)),
    ) {
        Text(
            "$symbol $label",
            modifier = Modifier.padding(horizontal = t.spacing.sm.dp, vertical = t.spacing.xs.dp),
            style = MaterialTheme.typography.labelLarge,
            color = Color(color),
        )
    }
}
