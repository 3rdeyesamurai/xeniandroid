package com.xenia.fold7.emulation

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import com.xenia.fold7.drivers.DriverBadgeKind
import com.xenia.fold7.fold.ViewportFit
import com.xenia.fold7.nativebridge.FoldPosture
import com.xenia.fold7.telemetry.HudOverlay
import com.xenia.fold7.telemetry.HudUiState
import com.xenia.fold7.ui.theme.LocalDesignTokens

/**
 * Emulation host layout. The game surface itself (a `SurfaceView` owned by Backend's surface_jni) is a placeholder in
 * M0. Layout rules: letterbox, never stretch (FR-FOLD-4); Flex split puts the game in the upper band and controls/HUD
 * in the lower band (FR-FOLD-5). **Nothing here rotates the surface** - pre-rotation lives in the native presenter blit.
 */
@Composable
fun EmulationScreen(
    hud: HudUiState,
    hudEnabled: Boolean,
    onSurfaceAttached: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
    driverBadge: DriverBadgeKind? = null,
) {
    DisposableEffect(Unit) {
        onSurfaceAttached(true)
        onDispose { onSurfaceAttached(false) }
    }
    // Full screen: the game fills the window. Flex split: the shell hands this destination only the band above the hinge
    // (XeniaApp.FlexShell), so the game and HUD stay in the top viewport line of sight and the controls live below the band.
    Box(modifier.fillMaxSize().background(Color.Black)) {
        GameViewport(Modifier.fillMaxSize())
        if (hudEnabled) HudOverlay(hud, Modifier.align(Alignment.TopStart).padding(LocalDesignTokens.current.spacing.sm.dp), driverBadge)
    }
}

/** Controls pane for the lower band in Flex; on-screen controls arrive with the input milestone (FR-INP-6, P2). */
@Composable
fun FlexControlsPane(modifier: Modifier = Modifier) {
    Column(modifier.fillMaxSize().background(MaterialTheme.colorScheme.background).padding(LocalDesignTokens.current.spacing.md.dp)) {
        Text("Controls (Flex)", color = MaterialTheme.colorScheme.onBackground)
        Text("On-screen controls arrive with the input milestone.", color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

fun postureLabel(p: FoldPosture): String = when (p) {
    FoldPosture.Cover -> "Cover"
    FoldPosture.UnfoldedFlat -> "Unfolded (flat)"
    FoldPosture.HalfOpenedFlex -> "Half-opened (Flex)"
}

/** Letterboxed 16:9 placeholder where the Vulkan SurfaceView will sit. */
@Composable
private fun GameViewport(modifier: Modifier) {
    BoxWithConstraints(modifier, contentAlignment = Alignment.Center) {
        val density = LocalDensity.current
        val rect = ViewportFit.fit(
            containerW = with(density) { maxWidth.roundToPx() },
            containerH = with(density) { maxHeight.roundToPx() },
            aspectW = ViewportFit.ASPECT_16_9.first,
            aspectH = ViewportFit.ASPECT_16_9.second,
        )
        Box(
            Modifier
                .size(with(density) { rect.width.toDp() }, with(density) { rect.height.toDp() })
                .background(Color(0xFF05070A)),
            contentAlignment = Alignment.Center,
        ) {
            Text("Game surface placeholder (16:9)", color = Color(0xFFAAB5C3))
        }
    }
}
