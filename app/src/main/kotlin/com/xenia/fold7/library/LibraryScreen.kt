package com.xenia.fold7.library

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.xenia.fold7.ui.components.CollapsibleSection
import com.xenia.fold7.ui.components.SectionCard
import com.xenia.fold7.ui.theme.LocalDesignTokens

@Composable
fun LibraryScreen(
    state: LibraryUiState,
    onAddFolder: () -> Unit,
    onRemoveFolder: (String) -> Unit,
    onRescan: () -> Unit,
    onPrepare: (TitleEntry) -> Unit,
    onLaunch: (TitleEntry) -> Unit,
    onMessageShown: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val t = LocalDesignTokens.current
    val snackbar = remember { SnackbarHostState() }
    LaunchedEffect(state.message) {
        state.message?.let {
            snackbar.showSnackbar(it)
            onMessageShown()
        }
    }
    Column(modifier.fillMaxSize().padding(t.spacing.md.dp)) {
        // The heading and the folder card scroll with the titles: a phone in
        // landscape is too short to keep them fixed above the list.
        LazyColumn(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(t.spacing.md.dp)) {
            // Section keys are prefixed so they can never equal a title's document URI.
            item(key = "section:heading") { Text("Game library", style = MaterialTheme.typography.headlineMedium, color = MaterialTheme.colorScheme.onBackground) }
            item(key = "section:folders") {
                // Starts open when no folder is known at first composition; later loads do not change it (the saved choice wins).
                CollapsibleSection("Folders", initiallyExpanded = state.folders.isEmpty(), summary = folderSummary(state.folders.size, state.scanning)) {
                    if (state.folders.isEmpty()) {
                        Text("No folders yet. Pick the folder that holds your own game files; access is read-only and remembered.", color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    state.folders.forEach { folder ->
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
                            Text(folder.substringAfterLast("%3A").ifBlank { folder }, Modifier.weight(1f), color = MaterialTheme.colorScheme.onSurface)
                            OutlinedButton(onClick = { onRemoveFolder(folder) }) { Text("Remove") }
                        }
                    }
                    Text(TitleScanner.XEX_NEEDS_FOLDER_NOTE, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Row(horizontalArrangement = Arrangement.spacedBy(t.spacing.sm.dp)) {
                        Button(onClick = onAddFolder) { Text("Add folder") }
                        OutlinedButton(onClick = onRescan, enabled = !state.scanning) { Text("Rescan") }
                        if (state.scanning) CircularProgressIndicator()
                    }
                }
            }
            items(state.titles, key = { it.documentUri }) { title ->
                SectionCard(title.name) {
                    Text("${title.format.label} \u00b7 ${formatSize(title.sizeBytes)}", color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Row(horizontalArrangement = Arrangement.spacedBy(t.spacing.sm.dp)) {
                        Button(onClick = { onPrepare(title) }) { Text("Open file (no copy)") }
                        OutlinedButton(onClick = { onLaunch(title) }, enabled = state.launchReady) {
                            Text(if (state.launchReady) "Launch" else "Starting driver\u2026")
                        }
                    }
                }
            }
        }
        SnackbarHost(snackbar)
    }
}

private fun folderSummary(count: Int, scanning: Boolean): String {
    val folders = when (count) {
        0 -> "No folders yet"
        1 -> "1 folder"
        else -> "$count folders"
    }
    return if (scanning) "$folders \u00b7 scanning\u2026" else folders
}

private fun formatSize(bytes: Long): String = when {
    bytes < 0 -> "size unknown"
    bytes >= 1L shl 30 -> "%.1f GiB".format(java.util.Locale.ROOT, bytes / (1024.0 * 1024.0 * 1024.0))
    else -> "%.1f MiB".format(java.util.Locale.ROOT, bytes / (1024.0 * 1024.0))
}
