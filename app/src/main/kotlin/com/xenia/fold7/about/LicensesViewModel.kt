package com.xenia.fold7.about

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
import java.io.IOException

/** Reads the packaged third-party notices; throws [IOException] when they are not in the build. */
fun interface LicenseTextSource {
    fun read(): String
}

data class LicensesUiState(
    val visible: Boolean = false,
    val loading: Boolean = false,
    val text: String? = null,
    /** Set instead of [text] when the notices could not be read. */
    val error: String? = null,
)

class LicensesViewModel(
    private val source: LicenseTextSource,
    private val ioDispatcher: CoroutineDispatcher = Dispatchers.IO,
) : ViewModel() {
    private val _state = MutableStateFlow(LicensesUiState())
    val state: StateFlow<LicensesUiState> = _state.asStateFlow()

    /** Shows the dialog; the notices are read once, on first open. */
    fun open() {
        val s = _state.value
        _state.update { it.copy(visible = true) }
        if (s.text != null || s.loading) return
        _state.update { it.copy(loading = true, error = null) }
        viewModelScope.launch {
            val result = withContext(ioDispatcher) {
                try {
                    Result.success(source.read())
                } catch (e: IOException) {
                    Result.failure(e)
                }
            }
            _state.update {
                it.copy(
                    loading = false,
                    text = result.getOrNull()?.takeIf { t -> t.isNotBlank() },
                    error = if (result.getOrNull().isNullOrBlank()) MISSING_MESSAGE else null,
                )
            }
        }
    }

    fun close() = _state.update { it.copy(visible = false) }

    companion object {
        const val LICENSES_ASSET = "licenses/THIRD_PARTY_NOTICES.md"
        const val MISSING_MESSAGE =
            "The open-source licence notices are not included in this build. They are in THIRD_PARTY_NOTICES.md in the source."
    }
}
