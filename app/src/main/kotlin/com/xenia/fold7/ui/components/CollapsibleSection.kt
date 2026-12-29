package com.xenia.fold7.ui.components

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import com.xenia.fold7.R
import com.xenia.fold7.ui.theme.GlassTone
import com.xenia.fold7.ui.theme.LocalDesignTokens
import com.xenia.fold7.ui.theme.XeniaMotion
import com.xenia.fold7.ui.theme.XeniaShape
import com.xenia.fold7.ui.theme.XeniaSize
import com.xenia.fold7.ui.theme.xeniaFocusRing

/** Expanded/collapsed flag of one section. Survives recomposition, configuration change and process death via [Saver]. */
@Stable
class CollapsibleState(initiallyExpanded: Boolean) {
    var expanded by mutableStateOf(initiallyExpanded)
        private set

    fun toggle() {
        expanded = !expanded
    }

    /** Chevron points down when collapsed and up when expanded. */
    val chevronDegrees: Float get() = if (expanded) 180f else 0f

    /** TalkBack state description. */
    val stateLabel: String get() = if (expanded) "Expanded" else "Collapsed"

    companion object {
        val Saver: Saver<CollapsibleState, Boolean> = Saver(save = { it.expanded }, restore = ::CollapsibleState)
    }
}

/** [initiallyExpanded] is read only the first time; afterwards the saved user choice wins. */
@Composable
fun rememberCollapsibleState(initiallyExpanded: Boolean): CollapsibleState =
    rememberSaveable(saver = CollapsibleState.Saver) { CollapsibleState(initiallyExpanded) }

/**
 * Tappable / D-pad-focusable section header: title, optional [summary] while collapsed, and a chevron that turns in
 * 200 ms. The chevron angle is read in the layer block, so the turn redraws only the icon.
 */
@Composable
fun CollapsibleHeader(title: String, state: CollapsibleState, modifier: Modifier = Modifier, summary: String? = null) {
    val t = LocalDesignTokens.current
    val rotation by animateFloatAsState(
        targetValue = state.chevronDegrees,
        animationSpec = tween(XeniaMotion.short4Ms, easing = XeniaMotion.standard),
        label = "chevron",
    )
    Row(
        modifier
            .fillMaxWidth()
            .defaultMinSize(minHeight = XeniaSize.touchMin)
            .xeniaFocusRing()
            .clip(XeniaShape.control)
            .clickable(onClickLabel = if (state.expanded) "Collapse" else "Expand", role = Role.Button, onClick = state::toggle)
            .semantics(mergeDescendants = true) {
                heading()
                stateDescription = state.stateLabel
            }
            .padding(vertical = t.spacing.xs.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(t.spacing.sm.dp),
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.primary)
            if (summary != null && !state.expanded) {
                Text(summary, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        Icon(
            painterResource(R.drawable.ic_xenia_chevron_down),
            contentDescription = null,
            tint = MaterialTheme.colorScheme.primary,
            modifier = Modifier.size(XeniaSize.icon).graphicsLayer { rotationZ = rotation },
        )
    }
}

/**
 * Glass card whose body expands and collapses under a [CollapsibleHeader]. Collapsed content leaves the composition, so
 * D-pad focus never lands on hidden controls. Keep screen state the body edits hoisted outside it.
 *
 * @param blocksTouches false over the game surface: the card itself then takes no input, only its header and controls do.
 */
@Composable
fun CollapsibleSection(
    title: String,
    modifier: Modifier = Modifier,
    initiallyExpanded: Boolean = false,
    summary: String? = null,
    tone: GlassTone = GlassTone.Panel,
    blocksTouches: Boolean = true,
    state: CollapsibleState = rememberCollapsibleState(initiallyExpanded),
    content: @Composable () -> Unit,
) {
    val body: @Composable () -> Unit = { CollapsibleBody(title, summary, state, content) }
    if (blocksTouches) {
        GlassPanel(modifier.fillMaxWidth(), tone = tone, content = body)
    } else {
        val shape = XeniaShape.card
        Box(modifier.fillMaxWidth().glass(shape, tone).clip(shape)) {
            CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onSurface, content = body)
        }
    }
}

@Composable
private fun CollapsibleBody(title: String, summary: String?, state: CollapsibleState, content: @Composable () -> Unit) {
    val t = LocalDesignTokens.current
    // At least sm all round: the header's focus ring is drawn outside its bounds and the card clips to its shape.
    Column(Modifier.padding(horizontal = t.spacing.md.dp, vertical = t.spacing.sm.dp)) {
        CollapsibleHeader(title, state, summary = summary)
        AnimatedVisibility(
            visible = state.expanded,
            enter = expandVertically(tween(XeniaMotion.short4Ms, easing = XeniaMotion.emphasizedDecelerate)) + fadeIn(tween(XeniaMotion.short4Ms)),
            exit = shrinkVertically(tween(XeniaMotion.short4Ms, easing = XeniaMotion.emphasizedAccelerate)) + fadeOut(tween(XeniaMotion.short2Ms)),
        ) {
            Column(
                Modifier.padding(top = t.spacing.xs.dp, bottom = t.spacing.md.dp),
                verticalArrangement = Arrangement.spacedBy(t.spacing.sm.dp),
            ) { content() }
        }
    }
}
