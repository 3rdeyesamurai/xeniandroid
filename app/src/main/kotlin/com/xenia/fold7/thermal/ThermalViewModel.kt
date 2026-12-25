package com.xenia.fold7.thermal

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.xenia.fold7.core.KeyValueStore
import com.xenia.fold7.nativebridge.RuntimeBridge
import com.xenia.fold7.nativebridge.XeStatus
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

data class ThermalUiState(
    val thermalModeEnabled: Boolean = false,
    /** Last native result for the toggle; `NotInitialized` just means no session is running yet. */
    val lastNativeStatus: XeStatus? = null,
    /** Sustained 30 (ADR-0013 decision 5): opt-in, default off. */
    val sustained30Enabled: Boolean = false,
    /** True while the heat warning is open; nothing is stored or sent to native until the user confirms. */
    val sustained30ConfirmPending: Boolean = false,
    /** Last native result for the fps floor. */
    val lastFloorStatus: XeStatus? = null,
    val isCharging: Boolean = false,
    val guidanceDontShowAgain: Boolean = false,
    val guidanceDismissedThisSession: Boolean = false,
    val guidance: GuidanceText,
) {
    val showGuidance: Boolean
        get() = BypassGuidance.shouldShow(isCharging, guidanceDontShowAgain, guidanceDismissedThisSession)

    /** The preference is stored; native applies it now (running session) or at the next launch. */
    val pendingUntilSession: Boolean get() = lastNativeStatus == XeStatus.NOT_INITIALIZED

    /** Stored; the runtime applies it when it starts (`RuntimeLifecycle.start`). */
    val floorPendingUntilRuntime: Boolean get() = lastFloorStatus == XeStatus.NOT_INITIALIZED

    /** Native refused the floor for a reason other than "not started yet". */
    val floorRejected: Boolean get() = lastFloorStatus != null && lastFloorStatus != XeStatus.OK && !floorPendingUntilRuntime
}

/**
 * Binary Thermal Mode toggle (FR-THM-1: Off = Standard, On = Thermal Mode), the Sustained 30 opt-in, and bypass-charging
 * guidance state. Thermal Mode and Sustained 30 are independent and may both be on.
 */
class ThermalViewModel(
    private val runtime: RuntimeBridge,
    private val store: KeyValueStore,
    power: PowerStateSource,
    manufacturer: String?,
) : ViewModel() {
    private val _state = MutableStateFlow(
        ThermalUiState(
            thermalModeEnabled = store.getBoolean(KEY_THERMAL_MODE, false),
            sustained30Enabled = store.getBoolean(KEY_SUSTAINED_30, false),
            guidanceDontShowAgain = store.getBoolean(KEY_GUIDANCE_OFF, false),
            guidance = BypassGuidance.textFor(manufacturer),
        ),
    )
    val state: StateFlow<ThermalUiState> = _state.asStateFlow()

    init {
        viewModelScope.launch { power.isCharging().collect { c -> _state.update { it.copy(isCharging = c) } } }
    }

    fun setThermalMode(enabled: Boolean) {
        store.putBoolean(KEY_THERMAL_MODE, enabled)
        val status = runtime.setThermalMode(enabled)
        _state.update { it.copy(thermalModeEnabled = enabled, lastNativeStatus = status) }
    }

    /** Call when a session starts so a preference chosen while idle reaches the governor (US-THM-2). */
    fun applyStoredModeToRuntime() {
        val status = runtime.setThermalMode(_state.value.thermalModeEnabled)
        val floor = sendFloor(_state.value.sustained30Enabled)
        _state.update { it.copy(lastNativeStatus = status, lastFloorStatus = floor) }
    }

    /** The switch: turning Sustained 30 on opens the heat warning first; turning it off applies at once. */
    fun requestSustained30(enabled: Boolean) {
        if (enabled == _state.value.sustained30Enabled) return
        if (enabled) _state.update { it.copy(sustained30ConfirmPending = true) } else applySustained30(false)
    }

    fun confirmSustained30() {
        if (!_state.value.sustained30ConfirmPending) return
        applySustained30(true)
    }

    fun cancelSustained30() = _state.update { it.copy(sustained30ConfirmPending = false) }

    private fun applySustained30(enabled: Boolean) {
        store.putBoolean(KEY_SUSTAINED_30, enabled)
        val status = sendFloor(enabled)
        _state.update { it.copy(sustained30Enabled = enabled, sustained30ConfirmPending = false, lastFloorStatus = status) }
    }

    /** A native library without `nativeRtSetFpsFloor` must not crash the screen; the stored choice still applies later. */
    private fun sendFloor(enabled: Boolean): XeStatus = try {
        runtime.setFpsFloor(fpsFloorFor(enabled))
    } catch (e: LinkageError) {
        XeStatus.UNSUPPORTED_PLATFORM_API
    }

    fun dismissGuidance(dontShowAgain: Boolean) {
        if (dontShowAgain) store.putBoolean(KEY_GUIDANCE_OFF, true)
        _state.update { it.copy(guidanceDismissedThisSession = true, guidanceDontShowAgain = it.guidanceDontShowAgain || dontShowAgain) }
    }

    /** Settings re-enable (FR-THM-7). */
    fun reenableGuidance() {
        store.putBoolean(KEY_GUIDANCE_OFF, false)
        _state.update { it.copy(guidanceDontShowAgain = false, guidanceDismissedThisSession = false) }
    }

    companion object {
        const val KEY_THERMAL_MODE = "thermal.mode"
        const val KEY_SUSTAINED_30 = "thermal.sustained30"
        const val KEY_GUIDANCE_OFF = "thermal.guidance.dontShowAgain"

        /** The governor's floor with Sustained 30 on; 0 turns the floor off. */
        const val SUSTAINED_30_FPS = 30

        fun fpsFloorFor(sustained30: Boolean): Int = if (sustained30) SUSTAINED_30_FPS else 0
    }
}
