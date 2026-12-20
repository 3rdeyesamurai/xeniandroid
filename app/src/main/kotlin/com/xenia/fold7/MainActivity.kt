package com.xenia.fold7

import android.graphics.Color
import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import com.xenia.fold7.drivers.DriverManagerViewModel
import com.xenia.fold7.fold.PostureEffect
import com.xenia.fold7.fold.PostureViewModel
import com.xenia.fold7.library.LibraryViewModel
import com.xenia.fold7.library.OpenGameTreeContract
import com.xenia.fold7.ui.ShellCallbacks
import com.xenia.fold7.ui.XeniaApp
import com.xenia.fold7.ui.theme.XeniaTheme

class MainActivity : ComponentActivity() {
    private val container: AppContainer get() = (application as XeniaApplication).container
    private val library by viewModels<LibraryViewModel> { container.viewModelFactory }
    private val drivers by viewModels<DriverManagerViewModel> { container.viewModelFactory }
    private val posture by viewModels<PostureViewModel> { container.viewModelFactory }

    /** Expected-SHA text typed before the picker opens; consumed when the ZIP comes back. */
    private var pendingExpectedSha: String = ""

    private val pickTree = registerForActivityResult(OpenGameTreeContract()) { uri: Uri? -> library.onTreePicked(uri?.toString()) }

    private val pickZip = registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) drivers.importZip(container.driverZipSource(uri), pendingExpectedSha)
        pendingExpectedSha = ""
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Dark-only app: pin light system-bar icons regardless of the system theme (SystemBarStyle.auto would follow it).
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
        )
        val callbacks = ShellCallbacks(
            onPickGameFolder = { pickTree.launch(Unit) },
            onPickDriverZip = { pickZip.launch(arrayOf("application/zip", "application/x-zip-compressed", "application/octet-stream")) },
        )
        setContent {
            XeniaTheme {
                PostureEffect(this, posture)
                XeniaApp(container, callbacks, driverExpectedSha = { pendingExpectedSha = it })
            }
        }
    }
}
