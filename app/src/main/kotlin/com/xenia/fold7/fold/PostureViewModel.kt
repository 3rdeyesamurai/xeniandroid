package com.xenia.fold7.fold

import androidx.lifecycle.ViewModel
import android.view.Surface
import com.xenia.fold7.core.KeyValueStore
import com.xenia.fold7.nativebridge.FoldPosture
import com.xenia.fold7.nativebridge.RuntimeBridge
import com.xenia.fold7.nativebridge.SurfaceUpdate
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

data class PostureUiState(
    val posture: FoldPosture = FoldPosture.UnfoldedFlat,
    val flexSplitEnabled: Boolean = true,
    val layout: GameLayout = GameLayout.FullScreen,
    val windowWidthPx: Int = 0,
    val windowHeightPx: Int = 0,
    /** Size of the game SurfaceView as laid out by the emulation screen; this, not the window, goes to native. */
    val viewportWidthPx: Int = 0,
    val viewportHeightPx: Int = 0,
)

/**
 * Holds posture + Flex split toggle and tells the runtime when the surface geometry or posture changes while a
 * surface is attached (FR-FOLD-3: swapchain rebuild without ending the session happens natively).
 */
class PostureViewModel(
    private val runtime: RuntimeBridge,
    private val store: KeyValueStore,
) : ViewModel() {
    private val _state = MutableStateFlow(PostureUiState(flexSplitEnabled = store.getBoolean(KEY_FLEX_SPLIT, true)))
    val state: StateFlow<PostureUiState> = _state.asStateFlow()

    private var surfaceAttached = false
    private var surface: Surface? = null
    private var lastSent: SurfaceUpdate? = null
    private var lastHinge: HingeSnapshot? = null
    private var metrics = HingeMetrics.forDensity(1f)

    /** @param density display density; converts the 32 dp safe band and 8 dp clearance to pixels. */
    fun onWindowChanged(window: WindowSnapshot, widthPx: Int, heightPx: Int, density: Float) {
        lastHinge = window.hinge
        metrics = HingeMetrics.forDensity(density)
        val posture = PostureMapper.map(window)
        _state.update {
            it.copy(
                posture = posture,
                windowWidthPx = widthPx,
                windowHeightPx = heightPx,
                layout = GameLayoutPlanner.plan(posture, it.flexSplitEnabled, window.hinge, heightPx, metrics),
            )
        }
        pushSurfaceUpdate()
    }

    fun setFlexSplitEnabled(enabled: Boolean) {
        store.putBoolean(KEY_FLEX_SPLIT, enabled)
        _state.update {
            it.copy(
                flexSplitEnabled = enabled,
                layout = GameLayoutPlanner.plan(it.posture, enabled, lastHinge, it.windowHeightPx, metrics),
            )
        }
        pushSurfaceUpdate()
    }

    /** The emulation screen reports the size of its SurfaceView (see [GameLayoutPlanner.viewport]). */
    fun setViewport(widthPx: Int, heightPx: Int) {
        _state.update { it.copy(viewportWidthPx = widthPx, viewportHeightPx = heightPx) }
        pushSurfaceUpdate()
    }

    /** Called by the SurfaceView host when a game surface appears/disappears. */
    fun setSurfaceAttached(attached: Boolean) {
        surfaceAttached = attached
        if (!attached) {
            // Native holds an ANativeWindow for the last non-null surface: release it before forgetting the update.
            lastSent?.takeIf { it.surface != null }?.let { runtime.updateSurface(it.copy(surface = null)) }
            surface = null
            lastSent = null
        }
        pushSurfaceUpdate()
    }

    /** The SurfaceView's surface (null once destroyed). Sent with the next [SurfaceUpdate] while the game view is attached. */
    fun setSurface(newSurface: Surface?) {
        surface = newSurface
        pushSurfaceUpdate()
    }

    private fun pushSurfaceUpdate() {
        if (!surfaceAttached) return
        val s = _state.value
        // A live surface needs a usable viewport; releasing a surface native still holds must always reach native.
        val releasing = surface == null && lastSent?.surface != null
        if (!releasing && (s.viewportWidthPx <= 0 || s.viewportHeightPx <= 0)) return
        val update = SurfaceUpdate(s.viewportWidthPx, s.viewportHeightPx, s.posture, s.flexSplitEnabled, surface)
        if (update == lastSent) return
        lastSent = update
        runtime.updateSurface(update)
    }

    companion object {
        const val KEY_FLEX_SPLIT = "fold.flexSplitEnabled"
    }
}
