package com.xenia.fold7

import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.Window
import com.xenia.fold7.input.AxisReader
import com.xenia.fold7.drivers.DriverManagerViewModel
import com.xenia.fold7.fold.PostureEffect
import com.xenia.fold7.fold.PostureViewModel
import com.xenia.fold7.library.LibraryViewModel
import com.xenia.fold7.library.OpenGameTreeContract
import com.xenia.fold7.ui.NativeUnavailableScreen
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

    /**
     * Gamepad capture without overriding Activity.dispatch* (androidx ComponentActivity marks those restricted): the window
     * callback is wrapped so key and joystick events reach input_mapper first while a game surface is attached.
     */
    private fun installGamepadCapture() {
        val original = window.callback
        window.callback = object : Window.Callback by original {
            override fun dispatchKeyEvent(event: KeyEvent): Boolean =
                container.gamepadRouter.onKey(event.keyCode, event.action, event.source, event.repeatCount) ||
                    (container.gamepadRouter.enabled &&
                        event.isFromSource(android.view.InputDevice.SOURCE_KEYBOARD) &&
                        container.guestUiInput.onKey(event)) ||
                    original.dispatchKeyEvent(event)

            override fun dispatchGenericMotionEvent(event: MotionEvent): Boolean {
                val taken = container.gamepadRouter.onMotion(
                    event.deviceId,
                    event.source,
                    event.actionMasked == MotionEvent.ACTION_MOVE,
                    AxisReader { event.getAxisValue(it) },
                )
                return taken || original.dispatchGenericMotionEvent(event)
            }
        }
    }

    override fun onStart() {
        super.onStart()
        if (!container.nativeBlocked) container.titlePauser.onActivityStarted()
    }

    override fun onPause() {
        container.pgoHook.onPause()
        super.onPause()
    }

    override fun onStop() {
        if (!container.nativeBlocked) container.titlePauser.onActivityStopped()
        container.pgoHook.onStop()
        super.onStop()
    }

    /** Starts the launcher activity in a fresh task, then exits so the next title gets a clean process. */
    private fun restartProcess() {
        startActivity(Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK))
        // Runtime.exit would run native static destructors while emulator threads are alive; a kill skips them.
        android.os.Process.killProcess(android.os.Process.myPid())
    }

    override fun onDestroy() {
        // Shut the runtime down only when the user is really leaving, not on rotation/fold recreation.
        if (isFinishing) container.stopRuntimeAsync()
        super.onDestroy()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (container.nativeBlocked) {
            setContent { XeniaTheme { NativeUnavailableScreen() } }
            return
        }
        container.startRuntimeAsync()
        installGamepadCapture()
        // Dark-only app: pin light system-bar icons regardless of the system theme (SystemBarStyle.auto would follow it).
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
        )
        val callbacks = ShellCallbacks(
            onPickGameFolder = { pickTree.launch(Unit) },
            onPickDriverZip = { pickZip.launch(arrayOf("application/zip", "application/x-zip-compressed", "application/octet-stream")) },
            onRestartProcess = ::restartProcess,
        )
        setContent {
            XeniaTheme {
                PostureEffect(this, posture)
                XeniaApp(container, callbacks, driverExpectedSha = { pendingExpectedSha = it })
            }
        }
    }
}
