package com.xenia.fold7.telemetry

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.xenia.fold7.R
import com.xenia.fold7.drivers.DriverBadgeKind
import com.xenia.fold7.ui.components.glass
import com.xenia.fold7.ui.theme.GlassTone
import com.xenia.fold7.ui.theme.XeniaFontFamily
import com.xenia.fold7.ui.theme.XeniaGovernorTier
import com.xenia.fold7.ui.theme.XeniaHud
import com.xenia.fold7.ui.theme.XeniaHudTextStyles
import com.xenia.fold7.ui.theme.XeniaStatusStyle

/** The HUD never scales past 1.3x the user's font size so a large font cannot cover the game (design/HANDOFF section 6). */
private const val MAX_HUD_FONT_SCALE = 1.3f

/** Neutral pill fill (white at 8%) drawn on the overlay glass. */
internal const val HUD_PILL_FILL = 0x14FFFFFFL

/**
 * Optional telemetry HUD (FR-TEL-3), default off. Anchored top-left of the game viewport by the caller (8 dp inset);
 * at most 420 dp wide; draws no input handling so touches pass through to the game. Row 1 is the mandatory data-source
 * badge; thermal state is spelled out with text and a glyph (FR-THM-6), never colour alone.
 */
@Composable
fun HudOverlay(state: HudUiState, modifier: Modifier = Modifier, driverBadge: DriverBadgeKind? = null) {
    val model = HudModel.from(state.snapshot, state.lastError, driverBadge)
    val density = LocalDensity.current
    CompositionLocalProvider(LocalDensity provides Density(density.density, fontScale = minOf(density.fontScale, MAX_HUD_FONT_SCALE))) {
        Column(
            modifier
                .widthIn(max = 420.dp)
                .glass(RoundedCornerShape(8.dp), GlassTone.Overlay)
                .padding(8.dp)
                .semantics { contentDescription = "Telemetry HUD" },
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            HudBadgeRow(model.badge)
            model.message?.let { Text(it, style = XeniaHudTextStyles.monoBody, color = XeniaHud.text) }
            if (model.pills.isNotEmpty()) HudPills(state.snapshot, model.pills)
            if (model.details.isNotEmpty()) {
                Column {
                    for (d in model.details) {
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                            Text(d.label, style = XeniaHudTextStyles.monoBody, color = XeniaHud.textMuted)
                            Spacer(Modifier.size(8.dp))
                            Text(d.value, style = XeniaHudTextStyles.monoBody, color = XeniaHud.text, textAlign = TextAlign.End)
                        }
                    }
                }
            }
        }
    }
}

/**
 * SIMULATED DATA (flask glyph, dashed white border) or ON-DEVICE (chip glyph, solid border): 24 dp high, 4 dp radius,
 * 8 dp horizontal padding, 12 sp bold with +0.5 sp tracking, white on the overlay glass. The dashed border is deliberately unlike
 * the solid coloured status badges so it cannot be read as a state.
 */
@Composable
private fun HudBadgeRow(badge: HudBadge) {
    Row(
        Modifier
            .defaultMinSize(minHeight = 24.dp)
            .semantics { contentDescription = badge.contentDescription }
            .drawBehind { drawHudBorder(dashed = !badge.onDeviceMeasured) }
            .padding(horizontal = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Icon(
            painterResource(if (badge.onDeviceMeasured) R.drawable.ic_xenia_chip else R.drawable.ic_xenia_flask),
            contentDescription = null,
            modifier = Modifier.size(16.dp),
            tint = XeniaHud.text,
        )
        Text(
            badge.text,
            style = XeniaHudTextStyles.label.copy(fontWeight = FontWeight.Bold, fontFamily = XeniaFontFamily.sans, letterSpacing = 0.5.sp),
            color = XeniaHud.text,
        )
    }
}

private fun androidx.compose.ui.graphics.drawscope.DrawScope.drawHudBorder(dashed: Boolean) {
    val w = 1.5.dp.toPx()
    drawRoundRect(
        color = XeniaHud.text,
        topLeft = Offset(w / 2f, w / 2f),
        size = Size(size.width - w, size.height - w),
        cornerRadius = CornerRadius(4.dp.toPx()),
        style = Stroke(width = w, pathEffect = if (dashed) PathEffect.dashPathEffect(floatArrayOf(6.dp.toPx(), 4.dp.toPx())) else null),
    )
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun HudPills(snapshot: TelemetrySnapshot?, pills: List<HudPill>) {
    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        for (p in pills) {
            val thermal = if (p.label == "THERMAL" && snapshot != null) XeniaGovernorTier.fromLevel(snapshot.thermalTier.code) else null
            HudPillView(p, thermal)
        }
    }
}

/** Thermal pills sit on their status container, which keeps the status hue >= 4.5:1 whatever game video is behind the HUD. */
@Composable
private fun HudPillView(pill: HudPill, thermal: XeniaStatusStyle?) {
    Row(
        Modifier
            .defaultMinSize(minHeight = 32.dp)
            .background(thermal?.container ?: Color(HUD_PILL_FILL), RoundedCornerShape(16.dp))
            .padding(horizontal = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        if (thermal != null) {
            Icon(painterResource(thermalGlyph(thermal)), contentDescription = null, modifier = Modifier.size(16.dp), tint = thermal.onContainer)
        }
        Text(pill.label, style = XeniaHudTextStyles.label, color = XeniaHud.textMuted)
        Text(pill.value, style = XeniaHudTextStyles.valueCompact, color = thermal?.onContainer ?: XeniaHud.text)
    }
}

private fun thermalGlyph(style: XeniaStatusStyle): Int = when (style) {
    XeniaGovernorTier.cool -> R.drawable.ic_xenia_snowflake
    XeniaGovernorTier.warm -> R.drawable.ic_xenia_flame
    else -> R.drawable.ic_xenia_flame_down
}
