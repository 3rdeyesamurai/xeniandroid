package com.xenia.fold7.library

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.xenia.fold7.emulation.LaunchOutcome
import com.xenia.fold7.emulation.TitleLauncher
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

data class LibraryUiState(
    val folders: List<String> = emptyList(),
    val titles: List<TitleEntry> = emptyList(),
    val scanning: Boolean = false,
    /** Last handoff outcome, shown as a snackbar-style message. */
    val lastHandoff: HandoffResult? = null,
    val message: String? = null,
    /** One-shot: set when native accepted a launch; the shell opens the emulation screen, then calls [LibraryViewModel.consumeLaunch]. */
    val openEmulation: Boolean = false,
    /** False until start-up has decided the Vulkan driver; Launch stays disabled until then. */
    val launchReady: Boolean = true,
)

class LibraryViewModel(
    private val permissions: TreePermissionGateway,
    private val lister: TreeLister,
    private val handoff: SafFdHandoff,
    private val ioDispatcher: CoroutineDispatcher = Dispatchers.IO,
    private val launcher: TitleLauncher? = null,
    /** The app's own `games` folder under the external files dir, listed besides the SAF folders. */
    private val localGamesDir: File? = null,
    /** Whether start-up has decided the Vulkan driver (`RuntimeLifecycle.driverStartup != null`). */
    driverReady: Flow<Boolean> = flowOf(true),
) : ViewModel() {
    private val _state = MutableStateFlow(LibraryUiState(folders = permissions.persistedTrees()))
    val state: StateFlow<LibraryUiState> = _state.asStateFlow()

    /** Set on the main thread while a handoff or launch runs; a second tap is ignored until it ends. */
    private var handoffInFlight = false

    init {
        rescan()
        viewModelScope.launch { driverReady.collect { ready -> _state.update { it.copy(launchReady = ready) } } }
    }

    /** Result of the picker. A null URI means the user cancelled. */
    fun onTreePicked(treeUri: String?) {
        if (treeUri == null) return
        try {
            permissions.takePersistableRead(treeUri)
        } catch (e: SecurityException) {
            _state.update { it.copy(message = "Could not keep access to that folder") }
            return
        }
        _state.update { it.copy(folders = permissions.persistedTrees()) }
        rescan()
    }

    fun removeFolder(treeUri: String) {
        permissions.release(treeUri)
        _state.update { it.copy(folders = permissions.persistedTrees()) }
        rescan()
    }

    fun rescan() {
        val folders = permissions.persistedTrees()
        _state.update { it.copy(folders = folders, scanning = true) }
        viewModelScope.launch {
            val titles = withContext(ioDispatcher) {
                val local = localGamesDir?.let { TitleScanner.scan(it.absolutePath, FileTreeLister()) }.orEmpty()
                local + folders.flatMap { TitleScanner.scan(it, lister) }
            }
            _state.update { it.copy(titles = titles, scanning = false) }
        }
    }

    /** Opens the title read-only and hands the detached fd to Rust `saf_vfs` ahead of launch. Local files need no handoff. */
    fun prepareTitle(title: TitleEntry) {
        if (title.isLocal) return _state.update { it.copy(message = "${title.name} is in the app's games folder, nothing to open") }
        if (!beginHandoff(title)) return
        viewModelScope.launch {
            try {
                val result = withContext(ioDispatcher) { handoff.handOff(title.documentUri) }
                _state.update { it.copy(lastHandoff = result, message = describe(title, result)) }
            } finally {
                handoffInFlight = false
            }
        }
    }

    /**
     * Claims the single handoff slot. Refused, with a message where the user needs one, while another handoff or launch is in
     * flight, while a title holds the host (a fresh descriptor would replace the one that title may reopen), and for a loose
     * `.xex` from a picked folder.
     */
    private fun beginHandoff(title: TitleEntry): Boolean {
        if (handoffInFlight) return false
        val refusal = when {
            title.format == TitleFormat.Xex && !title.isLocal -> TitleScanner.XEX_NEEDS_FOLDER_NOTE
            launcher?.canStart() == false -> "A title is already running. Stop it on the Play tab first."
            else -> null
        }
        if (refusal != null) {
            _state.update { it.copy(message = refusal) }
            return false
        }
        handoffInFlight = true
        return true
    }

    /**
     * Starts the title through [TitleLauncher]. A SAF title is handed to native first; a local file launches with its
     * absolute path. The emulation screen opens only when native returned OK.
     */
    fun launchTitle(title: TitleEntry) {
        val l = launcher ?: return _state.update { it.copy(message = "Native runtime is not available in this build") }
        if (!l.isDriverReady()) return _state.update { it.copy(message = TitleLauncher.DRIVER_NOT_READY_MESSAGE) }
        if (!beginHandoff(title)) return
        viewModelScope.launch {
            try {
                val (handed, outcome) = withContext(ioDispatcher) {
                    if (title.isLocal) {
                        null to l.launch(title.documentUri)
                    } else {
                        val h = handoff.handOff(title.documentUri)
                        h to if (h is HandoffResult.Registered) l.launch(title.documentUri) else null
                    }
                }
                val text = if (outcome != null) TitleLauncher.describe(title.name, outcome) else describe(title, handed!!)
                _state.update {
                    it.copy(
                        lastHandoff = handed ?: it.lastHandoff,
                        message = text,
                        // Only consumeLaunch clears the flag, so a later result cannot cancel a navigation in progress.
                        openEmulation = it.openEmulation || outcome == LaunchOutcome.Launched,
                    )
                }
            } finally {
                handoffInFlight = false
            }
        }
    }

    fun consumeLaunch() = _state.update { it.copy(openEmulation = false) }

    fun consumeMessage() = _state.update { it.copy(message = null) }

    private fun describe(title: TitleEntry, r: HandoffResult): String = when (r) {
        is HandoffResult.Registered -> "${title.name} ready (${r.sizeBytes} bytes, no copy)"
        is HandoffResult.OpenFailed -> "Unreadable: ${title.name} could not be opened"
        is HandoffResult.SizeUnknown -> "Unreadable: ${title.name} has no known size"
        is HandoffResult.NativeRejected -> "Unreadable: ${title.name} (${r.status.name})"
        is HandoffResult.BridgeUnavailable -> "Native runtime is not available in this build"
    }
}
