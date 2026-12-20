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
    val isCharging: Boolean = false,
    val guidanceDontShowAgain: Boolean = false,
    val guidanceDismissedThisSession: Boolean = false,
    val guidance: GuidanceText,
) {
    val showGuidance: Boolean
        get() = BypassGuidance.shouldShow(isCharging, guidanceDontShowAgain, guidanceDismissedThisSession)

    /** The preference is stored; native applies it now (running session) or at the next launch. */
    val pendingUntilSession: Boolean get() = lastNativeStatus == XeStatus.NOT_INITIALIZED
}

/** Binary Thermal Mode toggle (FR-THM-1: Off = Standard, On = Thermal Mode) + bypass-charging guidance state. */
class ThermalViewModel(
    private val runtime: RuntimeBridge,
    private val store: KeyValueStore,
    power: PowerStateSource,
    manufacturer: String?,
) : ViewModel() {
    private val _state = MutableStateFlow(
        ThermalUiState(
            thermalModeEnabled = store.getBoolean(KEY_THERMAL_MODE, false),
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
        _state.update { it.copy(lastNativeStatus = status) }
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
        const val KEY_GUIDANCE_OFF = "thermal.guidance.dontShowAgain"
    }
}
