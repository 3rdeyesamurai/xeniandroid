package com.xenia.fold7.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.xenia.fold7.ui.components.GlassPanel
import com.xenia.fold7.ui.components.xeniaBackdrop

/** Blocking error for a release build whose native library failed to load; nothing else is offered. */
@Composable
fun NativeUnavailableScreen(modifier: Modifier = Modifier) {
    Box(modifier.fillMaxSize().xeniaBackdrop().padding(24.dp), contentAlignment = Alignment.Center) {
        GlassPanel(Modifier.widthIn(max = 560.dp)) {
            Column(
                Modifier.padding(24.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Text("The emulator library could not be loaded", style = MaterialTheme.typography.headlineSmall, color = MaterialTheme.colorScheme.onSurface)
                Text(
                    "libxenia_android_core.so failed to load on this device, so no game can run. Reinstall the app or use a build for arm64-v8a.",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}
