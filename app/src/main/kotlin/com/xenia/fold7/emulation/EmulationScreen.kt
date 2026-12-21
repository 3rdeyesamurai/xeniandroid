package com.xenia.fold7.emulation

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import com.xenia.fold7.drivers.DriverBadgeKind
import com.xenia.fold7.fold.GameLayoutPlanner
import com.xenia.fold7.nativebridge.FoldPosture
import com.xenia.fold7.telemetry.HudOverlay
import com.xenia.fold7.telemetry.HudUiState
import com.xenia.fold7.ui.theme.LocalDesignTokens
import kotlinx.coroutines.delay

/**
 * Emulation host layout. The game surface is a `SurfaceView` sized to the largest exact 16:9 integer rectangle that fits
 * ([GameLayoutPlanner.viewport]); its size, not the window's, goes to native. Flex split puts the game in the upper band and
 * controls/HUD in the lower band (FR-FOLD-5). **Nothing here rotates the surface**: the presenter cannot pre-rotate, so the
 * screen requests sensor-landscape while it is shown and restores the previous request when it leaves. Whether the system
 * honours that request on the Fold 7 inner display is unverified on device.
 */
@Composable
fun EmulationScreen(
    hud: HudUiState,
    hudEnabled: Boolean,
    onSurfaceAttached: (Boolean) -> Unit,
    emulation: EmulationUiState,
    onRefresh: () -> Unit,
    onStop: () -> Unit,
    onViewport: (Int, Int) -> Unit,
    modifier: Modifier = Modifier,
    driverBadge: DriverBadgeKind? = null,
    /** Receives the SurfaceView's `Surface` when it is created and null when it is destroyed (native releases the window). */
    onSurface: (Surface?) -> Unit = {},
) {
    DisposableEffect(Unit) {
        onSurfaceAttached(true)
        onDispose { onSurfaceAttached(false) }
    }
    val activity = LocalContext.current.findActivity()
    DisposableEffect(activity) {
        val lock = activity?.let { a -> OrientationLock({ a.requestedOrientation }, { a.requestedOrientation = it }) }
        lock?.lock()
        onDispose { lock?.restore() }
    }
    val currentRefresh by rememberUpdatedState(onRefresh)
    val lifecycleOwner = LocalLifecycleOwner.current
    LaunchedEffect(lifecycleOwner) {
        // The poll runs only while the activity is visible.
        lifecycleOwner.lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                currentRefresh()
                delay(STATUS_POLL_MS)
            }
        }
    }
    val t = LocalDesignTokens.current
    Box(modifier.fillMaxSize().background(Color.Black)) {
        GameViewport(Modifier.fillMaxSize(), onSurface, onViewport)
        if (hudEnabled) HudOverlay(hud, Modifier.align(Alignment.TopStart).padding(t.spacing.sm.dp), driverBadge)
        Column(
            Modifier.align(Alignment.TopEnd).padding(t.spacing.sm.dp),
            horizontalAlignment = Alignment.End,
            verticalArrangement = Arrangement.spacedBy(t.spacing.sm.dp),
        ) {
            Text(emulation.status.describe(emulation.error), color = Color.White)
            emulation.message?.let { Text(it, color = Color.White) }
            Button(onClick = onStop, enabled = !emulation.stopping) { Text("Stop") }
        }
    }
}

private const val STATUS_POLL_MS = 250L

private tailrec fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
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

/** Exact-16:9 integer box holding the Vulkan `SurfaceView`; its `Surface` goes to native via [onSurface]. */
@Composable
private fun GameViewport(modifier: Modifier, onSurface: (Surface?) -> Unit, onViewport: (Int, Int) -> Unit) {
    // The SurfaceView factory runs once, so its callbacks must always reach the latest lambda (a stale capture would
    // hand Surfaces to a previous ViewModel/bridge after recomposition).
    val currentOnSurface by rememberUpdatedState(onSurface)
    val currentOnViewport by rememberUpdatedState(onViewport)
    BoxWithConstraints(modifier, contentAlignment = Alignment.Center) {
        val density = LocalDensity.current
        val rect = GameLayoutPlanner.viewport(with(density) { maxWidth.roundToPx() }, with(density) { maxHeight.roundToPx() })
        LaunchedEffect(rect.width, rect.height) { currentOnViewport(rect.width, rect.height) }
        Box(
            Modifier
                .size(with(density) { rect.width.toDp() }, with(density) { rect.height.toDp() })
                .background(Color(0xFF05070A)),
            contentAlignment = Alignment.Center,
        ) {
            AndroidView(
                modifier = Modifier.fillMaxSize(),
                factory = { ctx ->
                    SurfaceView(ctx).apply {
                        holder.addCallback(
                            object : SurfaceHolder.Callback {
                                override fun surfaceCreated(h: SurfaceHolder) = currentOnSurface(h.surface)

                                override fun surfaceChanged(h: SurfaceHolder, format: Int, width: Int, height: Int) = currentOnSurface(h.surface)

                                override fun surfaceDestroyed(h: SurfaceHolder) = currentOnSurface(null)
                            },
                        )
                    }
                },
            )
        }
    }
}
