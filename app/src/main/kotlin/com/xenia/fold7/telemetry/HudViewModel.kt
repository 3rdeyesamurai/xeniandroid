package com.xenia.fold7.telemetry

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.xenia.fold7.core.KeyValueStore
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

data class HudUiState(
    val enabled: Boolean = false,
    val snapshot: TelemetrySnapshot? = null,
    val parseFailures: Int = 0,
    val lastError: String? = null,
)

/** HUD is default-off (FR-TEL-4) and the source is collected only while it is on. */
class HudViewModel(
    private val source: TelemetrySource,
    private val store: KeyValueStore,
) : ViewModel() {
    private val _state = MutableStateFlow(HudUiState(enabled = store.getBoolean(KEY_HUD_ENABLED, false)))
    val state: StateFlow<HudUiState> = _state.asStateFlow()
    private var job: Job? = null

    init {
        if (_state.value.enabled) startCollecting()
    }

    fun setEnabled(enabled: Boolean) {
        store.putBoolean(KEY_HUD_ENABLED, enabled)
        _state.update { it.copy(enabled = enabled) }
        if (enabled) startCollecting() else stopCollecting()
    }

    private fun startCollecting() {
        if (job?.isActive == true) return
        job = viewModelScope.launch {
            source.snapshots().collect { result ->
                when (result) {
                    is TelemetryParseResult.Success -> _state.update { it.copy(snapshot = result.snapshot, lastError = null) }
                    is TelemetryParseResult.Failure -> _state.update {
                        it.copy(parseFailures = it.parseFailures + 1, lastError = result.reason)
                    }
                }
            }
        }
    }

    private fun stopCollecting() {
        job?.cancel()
        job = null
        _state.update { it.copy(snapshot = null) }
    }

    companion object {
        const val KEY_HUD_ENABLED = "hud.enabled"
    }
}
