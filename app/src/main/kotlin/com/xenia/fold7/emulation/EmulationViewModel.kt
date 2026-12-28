package com.xenia.fold7.emulation

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.xenia.fold7.nativebridge.RuntimeBridge
import com.xenia.fold7.nativebridge.XeStatus
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

enum class ExitAction { RestartProcess, BackToLibrary }

data class EmulationUiState(
    val status: CoreStatus = CoreStatus.UNKNOWN,
    /** `lastError()` while the core is failed or stopping, else "". */
    val error: String = "",
    val stopping: Boolean = false,
    val message: String? = null,
    /** One-shot: the shell performs it, then calls [EmulationViewModel.consumeExit]. */
    val exit: ExitAction? = null,
) {
    /** The in-game UI fades only over a title that runs normally; a failure or a stop in progress must stay readable. */
    val overlayMayFade: Boolean get() = status.state == CoreState.Running && !stopping && message == null
}

class EmulationViewModel(
    private val runtime: RuntimeBridge,
    private val ioDispatcher: CoroutineDispatcher = Dispatchers.IO,
) : ViewModel() {
    private val _state = MutableStateFlow(EmulationUiState())
    val state: StateFlow<EmulationUiState> = _state.asStateFlow()

    /** Reads the core status (an atomic read natively); the screen calls this about four times a second while visible. */
    fun refresh() {
        val status = try {
            CoreStatus.decode(runtime.coreStatus())
        } catch (e: LinkageError) {
            CoreStatus.UNKNOWN
        }
        val error = if (status.state == CoreState.Failed || status.state == CoreState.Stopping) runtime.lastError() else ""
        _state.update { it.copy(status = status, error = error) }
    }

    fun stop() {
        if (_state.value.stopping) return
        _state.update { it.copy(stopping = true, message = null) }
        viewModelScope.launch {
            val status = withContext(ioDispatcher) { runtime.stopTitle() }
            val exit = exitFor(status)
            val message = if (exit == null) "Could not stop (${status.name}) ${runtime.lastError()}".trim() else null
            _state.update { it.copy(stopping = false, exit = exit, message = message) }
        }
    }

    fun consumeExit() = _state.update { it.copy(exit = null) }

    companion object {
        /** RESTART_REQUIRED: the title is quiesced but the process must restart; OK: nothing to restart; anything else: stay. */
        fun exitFor(status: XeStatus): ExitAction? = when (status) {
            XeStatus.RESTART_REQUIRED -> ExitAction.RestartProcess
            XeStatus.OK -> ExitAction.BackToLibrary
            else -> null
        }
    }
}
