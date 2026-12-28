package com.xenia.fold7.emulation

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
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
import android.view.accessibility.AccessibilityManager
import android.view.inputmethod.InputMethodManager
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.xenia.fold7.drivers.DriverBadgeKind
import com.xenia.fold7.fold.GameLayoutPlanner
import com.xenia.fold7.nativebridge.FoldPosture
import com.xenia.fold7.telemetry.HudOverlay
import com.xenia.fold7.telemetry.HudUiState
import com.xenia.fold7.ui.components.CollapsibleSection
import com.xenia.fold7.ui.components.SectionCard
import com.xenia.fold7.ui.theme.GlassTone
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
    guestUi: GuestUiInput = GuestUiInput(null),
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
    DisposableEffect(activity) {
        val bars = activity?.window?.let { WindowCompat.getInsetsController(it, it.decorView) }
        bars?.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        bars?.hide(WindowInsetsCompat.Type.systemBars())
        onDispose { bars?.show(WindowInsetsCompat.Type.systemBars()) }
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
    val accessibility = LocalContext.current.getSystemService(AccessibilityManager::class.java)
    var touches by remember { mutableIntStateOf(0) }
    var revealed by remember { mutableStateOf(true) }
    LaunchedEffect(touches, emulation.overlayMayFade) {
        revealed = true
        if (!emulation.overlayMayFade) return@LaunchedEffect
        delay(OVERLAY_VISIBLE_MS)
        // A screen reader cannot tap "anywhere" to bring the controls back.
        revealed = accessibility?.isTouchExplorationEnabled == true
    }
    val overlayAlpha = if (revealed) 1f else FADED_OVERLAY_ALPHA
    Box(
        modifier.fillMaxSize().background(Color.Black).pointerInput(Unit) {
            // Watches without consuming, so the game still gets the touch. Counts on release: the tap that reveals the
            // panel must not also press Stop.
            awaitEachGesture {
                do {
                    val event = awaitPointerEvent(PointerEventPass.Initial)
                } while (event.changes.any { it.pressed })
                touches++
            }
        },
    ) {
        GameViewport(Modifier.fillMaxSize(), onSurface, onViewport, guestUi)
        if (hudEnabled) HudOverlay(hud, Modifier.align(Alignment.TopStart).padding(t.spacing.sm.dp).alpha(overlayAlpha), driverBadge)
        SessionPanel(emulation, revealed, onStop, Modifier.alpha(overlayAlpha).align(Alignment.TopEnd).padding(t.spacing.sm.dp).widthIn(max = SESSION_PANEL_MAX_WIDTH))
    }
}

/**
 * In-game session menu over the game surface. Its own composable, so expanding or collapsing it recomposes only this
 * panel and never [GameViewport]. Open by default so Stop stays one tap away; the status stays in the header when folded.
 * Stop is disabled while the panel is faded, so an unseen button cannot end the game.
 * Only the header and Stop take input; the rest of the panel passes touches through, as the plain overlay did.
 */
@Composable
private fun SessionPanel(emulation: EmulationUiState, revealed: Boolean, onStop: () -> Unit, modifier: Modifier) {
    val status = emulation.status.describe(emulation.error)
    CollapsibleSection("Session", modifier, initiallyExpanded = true, summary = status, tone = GlassTone.Overlay, blocksTouches = false) {
        Text(status, color = MaterialTheme.colorScheme.onSurface)
        emulation.message?.let { Text(it, color = MaterialTheme.colorScheme.onSurface) }
        Button(onClick = onStop, enabled = revealed && !emulation.stopping) { Text("Stop") }
    }
}

private val SESSION_PANEL_MAX_WIDTH = 280.dp

/** 97% transparent. */
private const val FADED_OVERLAY_ALPHA = 0.03f

/** How long the in-game UI stays readable after the title starts or the screen is touched. */
private const val OVERLAY_VISIBLE_MS = 4_000L

private const val STATUS_POLL_MS = 250L

private const val KEYBOARD_POLL_MS = 100L

private tailrec fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
}

/** Controls pane for the lower band in Flex; on-screen controls arrive with the input milestone (FR-INP-6, P2). */
@Composable
fun FlexControlsPane(modifier: Modifier = Modifier) {
    val t = LocalDesignTokens.current
    Box(modifier.fillMaxSize().padding(t.spacing.md.dp)) {
        SectionCard("Controls (Flex)", Modifier.fillMaxSize()) {
            Text("On-screen controls arrive with the input milestone.", color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

fun postureLabel(p: FoldPosture): String = when (p) {
    FoldPosture.Cover -> "Cover"
    FoldPosture.UnfoldedFlat -> "Unfolded (flat)"
    FoldPosture.HalfOpenedFlex -> "Half-opened (Flex)"
}

/** Exact-16:9 integer box holding the Vulkan `SurfaceView`; its `Surface` goes to native via [onSurface]. */
@Composable
private fun GameViewport(
    modifier: Modifier,
    onSurface: (Surface?) -> Unit,
    onViewport: (Int, Int) -> Unit,
    guestUi: GuestUiInput,
) {
    // The SurfaceView factory runs once, so its callbacks must always reach the latest lambda (a stale capture would
    // hand Surfaces to a previous ViewModel/bridge after recomposition).
    val currentOnSurface by rememberUpdatedState(onSurface)
    val currentOnViewport by rememberUpdatedState(onViewport)
    var surfaceView by remember { mutableStateOf<GameSurfaceView?>(null) }
    LaunchedEffect(surfaceView, guestUi) {
        val view = surfaceView ?: return@LaunchedEffect
        val imm = view.context.getSystemService(InputMethodManager::class.java)
        var shown = false
        try {
            while (true) {
                val wants = guestUi.wantsText()
                if (wants != shown) {
                    view.wantsText = wants
                    if (wants) {
                        view.requestFocus()
                        imm?.restartInput(view)
                        imm?.showSoftInput(view, InputMethodManager.SHOW_IMPLICIT)
                    } else {
                        imm?.hideSoftInputFromWindow(view.windowToken, 0)
                    }
                    shown = wants
                }
                delay(KEYBOARD_POLL_MS)
            }
        } finally {
            view.wantsText = false
            imm?.hideSoftInputFromWindow(view.windowToken, 0)
        }
    }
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
                    GameSurfaceView(ctx, guestUi).apply {
                        attachSurfaceCallbacks { currentOnSurface(it) }
                        surfaceView = this
                    }
                },
                update = { view ->
                    if (surfaceView !== view) surfaceView = view
                },
            )
        }
    }
}
