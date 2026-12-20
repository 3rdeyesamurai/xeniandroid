package com.xenia.fold7.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationRail
import androidx.compose.material3.NavigationRailItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import com.xenia.fold7.AppContainer
import com.xenia.fold7.drivers.DriverManagerScreen
import com.xenia.fold7.drivers.DriverManagerViewModel
import com.xenia.fold7.emulation.EmulationScreen
import com.xenia.fold7.fold.PostureViewModel
import com.xenia.fold7.input.ControllerMapperViewModel
import com.xenia.fold7.input.ControllerScreen
import com.xenia.fold7.library.LibraryScreen
import com.xenia.fold7.library.LibraryViewModel
import com.xenia.fold7.nativebridge.FoldPosture
import com.xenia.fold7.nativebridge.NativeDiagnosticsViewModel
import com.xenia.fold7.telemetry.HudViewModel
import com.xenia.fold7.thermal.PerformanceScreen
import com.xenia.fold7.thermal.ThermalViewModel

/** Pickers live in the Activity (ActivityResult APIs); the shell only asks for them. */
class ShellCallbacks(val onPickGameFolder: () -> Unit, val onPickDriverZip: () -> Unit)

@Composable
fun XeniaApp(container: AppContainer, callbacks: ShellCallbacks, driverExpectedSha: (String) -> Unit) {
    val factory = container.viewModelFactory
    val posture = viewModel<PostureViewModel>(factory = factory)
    val library = viewModel<LibraryViewModel>(factory = factory)
    val drivers = viewModel<DriverManagerViewModel>(factory = factory)
    val thermal = viewModel<ThermalViewModel>(factory = factory)
    val mapper = viewModel<ControllerMapperViewModel>(factory = factory)
    val hud = viewModel<HudViewModel>(factory = factory)
    val nativeDiagnostics = viewModel<NativeDiagnosticsViewModel>(factory = factory)

    val postureState by posture.state.collectAsStateWithLifecycle()
    val libraryState by library.state.collectAsStateWithLifecycle()
    val driverState by drivers.state.collectAsStateWithLifecycle()
    val thermalState by thermal.state.collectAsStateWithLifecycle()
    val mapperState by mapper.state.collectAsStateWithLifecycle()
    val hudState by hud.state.collectAsStateWithLifecycle()
    val nativeState by nativeDiagnostics.state.collectAsStateWithLifecycle()

    LaunchedEffect(Unit) { container.gamepads.gamepads().collect { mapper.onGamepadsChanged(it) } }

    val nav = rememberNavController()
    val backStack by nav.currentBackStackEntryAsState()
    val current = AppDestination.entries.firstOrNull { it.route == backStack?.destination?.route } ?: AppDestination.Library
    // Cover display is narrow: bottom bar. Wider postures get a rail so content keeps its width.
    val compact = postureState.posture == FoldPosture.Cover
    val navigate: (AppDestination) -> Unit = { d ->
        nav.navigate(d.route) {
            popUpTo(AppDestination.Library.route) { saveState = true }
            launchSingleTop = true
            restoreState = true
        }
    }

    Surface(Modifier.fillMaxSize()) {
        Scaffold(
            bottomBar = {
                if (compact) {
                    NavigationBar {
                        AppDestination.entries.forEach { d ->
                            NavigationBarItem(selected = d == current, onClick = { navigate(d) }, icon = { Icon(painterResource(d.iconRes), contentDescription = null) }, label = { Text(d.label) }, alwaysShowLabel = true)
                        }
                    }
                }
            },
        ) { inner ->
            Row(Modifier.fillMaxSize().padding(inner)) {
                if (!compact) {
                    NavigationRail {
                        AppDestination.entries.forEach { d ->
                            NavigationRailItem(selected = d == current, onClick = { navigate(d) }, icon = { Icon(painterResource(d.iconRes), contentDescription = null) }, label = { Text(d.label) }, alwaysShowLabel = true)
                        }
                    }
                }
                Box(Modifier.weight(1f)) {
                    NavHost(nav, startDestination = AppDestination.Library.route) {
                        composable(AppDestination.Library.route) {
                            LibraryScreen(libraryState, callbacks.onPickGameFolder, library::removeFolder, library::rescan, library::prepareTitle, library::consumeMessage)
                        }
                        composable(AppDestination.Play.route) {
                            EmulationScreen(postureState, hudState, hudState.enabled, posture::setSurfaceAttached)
                        }
                        composable(AppDestination.Drivers.route) {
                            DriverManagerScreen(
                                state = driverState,
                                onImport = { sha -> driverExpectedSha(sha); callbacks.onPickDriverZip() },
                                onUse = drivers::activate,
                                onDelete = drivers::delete,
                                onRollback = drivers::rollback,
                                onSysmemChange = drivers::setSysmemFallback,
                                onMessageShown = drivers::consumeMessage,
                            )
                        }
                        composable(AppDestination.Controller.route) {
                            ControllerScreen(
                                state = mapperState,
                                onRemap = mapper::startListening,
                                onCancel = mapper::cancelListening,
                                onKeyCaptured = mapper::onKeyCaptured,
                                onSwap = mapper::resolveConflictBySwapping,
                                onResetButton = mapper::resetButton,
                                onResetAll = mapper::resetAll,
                                onDeadzones = mapper::setDeadzones,
                                onPauseOnDisconnect = mapper::setPauseOnDisconnect,
                            )
                        }
                        composable(AppDestination.Thermal.route) {
                            PerformanceScreen(
                                thermal = thermalState,
                                hudEnabled = hudState.enabled,
                                flexSplitEnabled = postureState.flexSplitEnabled,
                                onThermalMode = thermal::setThermalMode,
                                onDismissGuidance = thermal::dismissGuidance,
                                onReenableGuidance = thermal::reenableGuidance,
                                onHudChange = hud::setEnabled,
                                onFlexSplitChange = posture::setFlexSplitEnabled,
                                nativeRuntime = nativeState,
                            )
                        }
                    }
                }
            }
        }
    }
}
