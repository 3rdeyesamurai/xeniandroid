package com.xenia.fold7.library

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

data class LibraryUiState(
    val folders: List<String> = emptyList(),
    val titles: List<TitleEntry> = emptyList(),
    val scanning: Boolean = false,
    /** Last handoff outcome, shown as a snackbar-style message. */
    val lastHandoff: HandoffResult? = null,
    val message: String? = null,
)

class LibraryViewModel(
    private val permissions: TreePermissionGateway,
    private val lister: TreeLister,
    private val handoff: SafFdHandoff,
    private val ioDispatcher: CoroutineDispatcher = Dispatchers.IO,
) : ViewModel() {
    private val _state = MutableStateFlow(LibraryUiState(folders = permissions.persistedTrees()))
    val state: StateFlow<LibraryUiState> = _state.asStateFlow()

    init {
        rescan()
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
            val titles = withContext(ioDispatcher) { folders.flatMap { TitleScanner.scan(it, lister) } }
            _state.update { it.copy(titles = titles, scanning = false) }
        }
    }

    /** Opens the title read-only and hands the detached fd to Rust `saf_vfs` ahead of launch. */
    fun prepareTitle(title: TitleEntry) {
        viewModelScope.launch {
            val result = withContext(ioDispatcher) { handoff.handOff(title.documentUri) }
            _state.update { it.copy(lastHandoff = result, message = describe(title, result)) }
        }
    }

    fun consumeMessage() = _state.update { it.copy(message = null) }

    private fun describe(title: TitleEntry, r: HandoffResult): String = when (r) {
        is HandoffResult.Registered -> "${title.name} ready (${r.sizeBytes} bytes, no copy)"
        is HandoffResult.OpenFailed -> "Unreadable: ${title.name} could not be opened"
        is HandoffResult.SizeUnknown -> "Unreadable: ${title.name} has no known size"
        is HandoffResult.NativeRejected -> "Unreadable: ${title.name} (${r.status.name})"
        is HandoffResult.BridgeUnavailable -> "Native runtime is not available in this build"
    }
}
