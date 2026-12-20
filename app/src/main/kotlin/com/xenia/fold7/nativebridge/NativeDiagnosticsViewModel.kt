package com.xenia.fold7.nativebridge

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch

/** Runs the JNI probe off the main thread (library load) and exposes the result; `null` while the probe is still running. */
class NativeDiagnosticsViewModel(
    private val probe: NativeRuntimeProbe,
    private val dispatcher: CoroutineDispatcher = Dispatchers.Default,
) : ViewModel() {
    private val _state = MutableStateFlow<NativeRuntimeDiagnostics?>(null)
    val state: StateFlow<NativeRuntimeDiagnostics?> = _state.asStateFlow()

    init {
        refresh()
    }

    fun refresh() {
        viewModelScope.launch(dispatcher) { _state.value = probe.probe() }
    }
}
