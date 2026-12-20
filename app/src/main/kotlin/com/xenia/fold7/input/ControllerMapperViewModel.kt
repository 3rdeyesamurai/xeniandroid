package com.xenia.fold7.input

import androidx.lifecycle.ViewModel
import com.xenia.fold7.core.KeyValueStore
import com.xenia.fold7.nativebridge.InputConfigBridge
import com.xenia.fold7.nativebridge.XeStatus
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

data class GamepadInfo(val deviceId: Int, val name: String)

data class ControllerMapperUiState(
    val mapping: ControllerMapping = ControllerMapping.DEFAULT,
    val deadzones: DeadzoneConfig = DeadzoneConfig(),
    val pauseOnDisconnect: Boolean = true,
    /** Button currently waiting for the next key press, if any. */
    val listeningFor: XInputButton? = null,
    /** Set when the captured key is already bound; UI offers swap or cancel. */
    val pendingConflict: PendingConflict? = null,
    val gamepads: List<GamepadInfo> = emptyList(),
    val nativeStatus: XeStatus? = null,
)

data class PendingConflict(val target: XInputButton, val keyCode: Int, val existing: XInputButton)

class ControllerMapperViewModel(
    private val store: KeyValueStore,
    private val inputConfig: InputConfigBridge,
) : ViewModel() {
    private val _state = MutableStateFlow(load())
    val state: StateFlow<ControllerMapperUiState> = _state.asStateFlow()

    init {
        push()
    }

    fun startListening(button: XInputButton) = _state.update { it.copy(listeningFor = button, pendingConflict = null) }

    fun cancelListening() = _state.update { it.copy(listeningFor = null, pendingConflict = null) }

    /** Feed Android key codes here while [ControllerMapperUiState.listeningFor] is set. Returns true if consumed. */
    fun onKeyCaptured(keyCode: Int): Boolean {
        val target = _state.value.listeningFor ?: return false
        if (keyCode in RESERVED_KEYS) return true // system keys are consumed but never bindable
        when (val result = _state.value.mapping.rebind(target, keyCode, ConflictPolicy.Reject)) {
            is RebindResult.Applied -> commit { it.copy(mapping = result.mapping, listeningFor = null, pendingConflict = null) }
            is RebindResult.Conflict -> _state.update {
                it.copy(pendingConflict = PendingConflict(target, keyCode, result.existing))
            }
        }
        return true
    }

    fun resolveConflictBySwapping() {
        val conflict = _state.value.pendingConflict ?: return
        val result = _state.value.mapping.rebind(conflict.target, conflict.keyCode, ConflictPolicy.Swap)
        if (result is RebindResult.Applied) {
            commit { it.copy(mapping = result.mapping, listeningFor = null, pendingConflict = null) }
        }
    }

    fun resetButton(button: XInputButton) = commit { it.copy(mapping = it.mapping.resetButton(button)) }

    fun resetAll() = commit {
        it.copy(mapping = ControllerMapping.DEFAULT, deadzones = DeadzoneConfig(), listeningFor = null, pendingConflict = null)
    }

    fun setDeadzones(left: Float, right: Float, trigger: Float) =
        commit { it.copy(deadzones = DeadzoneConfig.coerced(left, right, trigger)) }

    fun setPauseOnDisconnect(enabled: Boolean) = commit { it.copy(pauseOnDisconnect = enabled) }

    fun onGamepadsChanged(pads: List<GamepadInfo>) = _state.update { it.copy(gamepads = pads) }

    private fun commit(edit: (ControllerMapperUiState) -> ControllerMapperUiState) {
        _state.update(edit)
        val s = _state.value
        store.putString(KEY_MAPPING, s.mapping.serialize())
        store.putString(KEY_DEADZONES, "${s.deadzones.leftStick},${s.deadzones.rightStick},${s.deadzones.trigger}")
        store.putBoolean(KEY_PAUSE, s.pauseOnDisconnect)
        push()
    }

    private fun push() {
        val s = _state.value
        val status = inputConfig.applyConfig(InputConfig(s.mapping, s.deadzones, s.pauseOnDisconnect))
        _state.update { it.copy(nativeStatus = status) }
    }

    private fun load(): ControllerMapperUiState {
        val dz = store.getString(KEY_DEADZONES)?.split(',')?.mapNotNull { it.toFloatOrNull() }
        val deadzones = if (dz != null && dz.size == 3) DeadzoneConfig.coerced(dz[0], dz[1], dz[2]) else DeadzoneConfig()
        return ControllerMapperUiState(
            mapping = ControllerMapping.deserialize(store.getString(KEY_MAPPING)),
            deadzones = deadzones,
            pauseOnDisconnect = store.getBoolean(KEY_PAUSE, true),
        )
    }

    companion object {
        /** System navigation keys that must never be captured as a controller binding. */
        val RESERVED_KEYS = setOf(
            android.view.KeyEvent.KEYCODE_BACK,
            android.view.KeyEvent.KEYCODE_HOME,
            android.view.KeyEvent.KEYCODE_APP_SWITCH,
            android.view.KeyEvent.KEYCODE_POWER,
        )
        const val KEY_MAPPING = "input.mapping"
        const val KEY_DEADZONES = "input.deadzones"
        const val KEY_PAUSE = "input.pauseOnDisconnect"
    }
}
