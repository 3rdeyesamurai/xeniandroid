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
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.unit.dp
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.res.painterResource
import androidx.compose.material3.Icon
import androidx.compose.foundation.layout.size
import com.xenia.fold7.drivers.DriverBadgeKind
import com.xenia.fold7.ui.theme.GlassTone
import com.xenia.fold7.ui.theme.LocalDesignTokens

/** Always-open glass card. Use [CollapsibleSection] for groups the user can fold away. */
@Composable
fun SectionCard(title: String, modifier: Modifier = Modifier, tone: GlassTone = GlassTone.Panel, content: @Composable () -> Unit) {
    val t = LocalDesignTokens.current
    GlassPanel(modifier.fillMaxWidth(), shape = RoundedCornerShape(t.radius.md.dp), tone = tone) {
        Column(Modifier.padding(t.spacing.md.dp), verticalArrangement = Arrangement.spacedBy(t.spacing.sm.dp)) {
            Text(
                title,
                style = MaterialTheme.typography.titleMedium,
                color = MaterialTheme.colorScheme.primary,
                modifier = Modifier.semantics { heading() },
            )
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

/**
 * Driver status badge (design/HANDOFF section 5). The label text and the glyph are always drawn and TalkBack gets the
 * full description, so state is never carried by colour alone: 28 dp high, 8 dp radius, 1 dp border, 18 dp glyph.
 */
@Composable
fun DriverStatusBadge(kind: DriverBadgeKind, modifier: Modifier = Modifier) {
    val style = kind.style
    Surface(
        modifier = modifier.semantics(mergeDescendants = true) { contentDescription = kind.talkBack },
        shape = RoundedCornerShape(8.dp),
        color = style.container,
        border = BorderStroke(1.dp, style.border),
    ) {
        Row(
            Modifier.defaultMinSize(minHeight = 28.dp).padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Icon(painterResource(style.glyph.iconRes()), contentDescription = null, modifier = Modifier.size(18.dp), tint = style.onContainer)
            Text(kind.label, style = MaterialTheme.typography.labelMedium.copy(fontWeight = FontWeight.SemiBold), color = style.onContainer)
        }
    }
}
