package com.xenia.fold7.nativebridge

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.xenia.fold7.telemetry.NativeHudSnapshotParser
import com.xenia.fold7.telemetry.NativeSessionInfo
import com.xenia.fold7.telemetry.TelemetryParseResult
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/**
 * Runtime / AAudio / ADPF diagnostics shown on the Thermal screen. Values come from native calls only.
 * The JNI facade (`NativeRuntime`) exposes no AAudio stream query and no ADPF session query in this build; the only native
 * ADPF facts are `adpf_target_fps` and `thermal_tier` in the latest telemetry slot, and the audio mode lives in the telemetry
 * *session* export. So AAudio is reported as not exposed rather than guessed.
 */
data class RuntimeLiveDiagnostics(
    val runtimeState: String = "Runtime state unknown",
    val adpf: String = "ADPF: no frames yet (start a title)",
    val audio: String = "AAudio: not exposed by the native JNI facade in this build",
    val lastExport: String? = null,
)

/** Runs the JNI probe off the main thread (library load) and exposes the result; `null` while the probe is still running. */
class NativeDiagnosticsViewModel(
    private val probe: NativeRuntimeProbe,
    private val dispatcher: CoroutineDispatcher = Dispatchers.Default,
    private val lifecycle: RuntimeLifecycle? = null,
    private val bridges: NativeBridges? = null,
    /** Absolute path for the next diagnostic ZIP; empty when the app has nowhere to write. */
    private val diagnosticZipPath: () -> String = { "" },
) : ViewModel() {
    private val _state = MutableStateFlow<NativeRuntimeDiagnostics?>(null)
    val state: StateFlow<NativeRuntimeDiagnostics?> = _state.asStateFlow()

    private val _live = MutableStateFlow(RuntimeLiveDiagnostics())
    val live: StateFlow<RuntimeLiveDiagnostics> = _live.asStateFlow()

    init {
        refresh()
    }

    fun refresh() {
        viewModelScope.launch(dispatcher) {
            _state.value = probe.probe()
            refreshLive()
        }
    }

    private fun refreshLive() {
        val runtimeState = when (val s = lifecycle?.lastStatus) {
            null -> if (lifecycle == null) "Runtime: using in-app stand-ins (no native library)" else "Runtime: not started"
            XeStatus.OK, XeStatus.ALREADY_INITIALIZED -> "Runtime: initialised"
            else -> "Runtime: init failed (${s.name})"
        }
        val adpf = bridges?.let { adpfLine(it.telemetry) } ?: RuntimeLiveDiagnostics().adpf
        _live.update { it.copy(runtimeState = runtimeState, adpf = adpf) }
    }

    private fun adpfLine(telemetry: TelemetryBridge): String {
        val snap = try {
            telemetry.snapshotHud().json
        } catch (e: LinkageError) {
            null
        } ?: return RuntimeLiveDiagnostics().adpf
        return when (val r = NativeHudSnapshotParser.parse(snap, NativeSessionInfo.UNKNOWN, physicalDevice = true)) {
            is TelemetryParseResult.Success ->
                "ADPF: target ${r.snapshot.adpfTargetFps} FPS, thermal tier T${r.snapshot.thermalTier.code} (latest native slot)"
            is TelemetryParseResult.Failure -> RuntimeLiveDiagnostics().adpf
        }
    }

    /** Writes a diagnostic ZIP through `xe_rt_export_diagnostic_zip` and reports the outcome (and the path on success). */
    fun exportDiagnostics() {
        val runtime = bridges?.runtime ?: return _live.update { it.copy(lastExport = "Export unavailable: no native runtime") }
        val path = diagnosticZipPath()
        if (path.isEmpty()) return _live.update { it.copy(lastExport = "Export unavailable: no writable location") }
        viewModelScope.launch(dispatcher) {
            val status = try {
                runtime.exportDiagnosticZip(path)
            } catch (e: LinkageError) {
                XeStatus.UNSUPPORTED_PLATFORM_API
            }
            _live.update { it.copy(lastExport = if (status == XeStatus.OK) "Diagnostics saved to $path" else "Export failed (${status.name})") }
        }
    }
}
