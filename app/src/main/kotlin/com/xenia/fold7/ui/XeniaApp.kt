package com.xenia.fold7.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationRail
import androidx.compose.material3.NavigationRailItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import com.xenia.fold7.ui.components.LocalControlsBandTopPx
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.movableContentOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import com.xenia.fold7.ui.theme.XeniaSize
import androidx.compose.foundation.layout.widthIn
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.Alignment
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import com.xenia.fold7.ui.components.glassBar
import com.xenia.fold7.ui.components.glassNavigationBarItemColors
import com.xenia.fold7.ui.components.glassNavigationRailItemColors
import com.xenia.fold7.ui.components.xeniaBackdrop
import com.xenia.fold7.ui.theme.xeniaFocusRing
import androidx.compose.ui.res.painterResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import com.xenia.fold7.AppContainer
import com.xenia.fold7.about.LicensesDialog
import com.xenia.fold7.about.LicensesViewModel
import com.xenia.fold7.drivers.DriverBadgeKind
import com.xenia.fold7.drivers.DriverManagerScreen
import com.xenia.fold7.drivers.DriverManagerViewModel
import com.xenia.fold7.emulation.EmulationScreen
import com.xenia.fold7.emulation.EmulationViewModel
import com.xenia.fold7.emulation.ExitAction
import com.xenia.fold7.emulation.FlexControlsPane
import com.xenia.fold7.fold.GameLayout
import com.xenia.fold7.fold.PostureViewModel
import com.xenia.fold7.input.ControllerMapperViewModel
import com.xenia.fold7.input.ControllerScreen
import com.xenia.fold7.library.LibraryScreen
import com.xenia.fold7.library.LibraryViewModel
import com.xenia.fold7.nativebridge.NativeDiagnosticsViewModel
import com.xenia.fold7.telemetry.HudViewModel
import com.xenia.fold7.thermal.PerformanceScreen
import com.xenia.fold7.thermal.ThermalViewModel

/** Pickers live in the Activity (ActivityResult APIs); the shell only asks for them. */
class ShellCallbacks(val onPickGameFolder: () -> Unit, val onPickDriverZip: () -> Unit, val onRestartProcess: () -> Unit = {})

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
    val emulation = viewModel<EmulationViewModel>(factory = factory)
    val licenses = viewModel<LicensesViewModel>(factory = factory)

    val postureState by posture.state.collectAsStateWithLifecycle()
    val libraryState by library.state.collectAsStateWithLifecycle()
    val driverState by drivers.state.collectAsStateWithLifecycle()
    val thermalState by thermal.state.collectAsStateWithLifecycle()
    val mapperState by mapper.state.collectAsStateWithLifecycle()
    val hudState by hud.state.collectAsStateWithLifecycle()
    val nativeState by nativeDiagnostics.state.collectAsStateWithLifecycle()
    val nativeLive by nativeDiagnostics.live.collectAsStateWithLifecycle()
    val emulationState by emulation.state.collectAsStateWithLifecycle()
    val licensesState by licenses.state.collectAsStateWithLifecycle()

    LaunchedEffect(Unit) {
        container.gamepads.gamepads().collect {
            mapper.onGamepadsChanged(it)
            container.gamepadRouter.onGamepadsChanged(it.size)
        }
    }

    val nav = rememberNavController()
    val backStack by nav.currentBackStackEntryAsState()
    val current = AppDestination.entries.firstOrNull { it.route == backStack?.destination?.route } ?: AppDestination.Library
    // Navigation follows the current window's size class (Compact: bottom bar, Medium/Expanded: rail), not the posture.
    val config = LocalConfiguration.current
    val shell = ShellLayout.from(config.screenWidthDp.toFloat(), config.screenHeightDp.toFloat())
    val compact = shell.navigation == NavigationStyle.BottomBar
    val navigate: (AppDestination) -> Unit = { d ->
        nav.navigate(d.route) {
            popUpTo(AppDestination.Library.route) { saveState = true }
            launchSingleTop = true
            restoreState = true
        }
    }
    LaunchedEffect(libraryState.openEmulation) {
        if (libraryState.openEmulation) {
            navigate(AppDestination.Play)
            library.consumeLaunch()
        }
    }
    LaunchedEffect(emulationState.exit) {
        when (emulationState.exit) {
            ExitAction.RestartProcess -> callbacks.onRestartProcess()
            ExitAction.BackToLibrary -> navigate(AppDestination.Library)
            null -> return@LaunchedEffect
        }
        emulation.consumeExit()
    }
    val destinations: @Composable () -> Unit = {
        NavHost(nav, startDestination = AppDestination.Library.route) {
            composable(AppDestination.Library.route) {
                LibraryScreen(libraryState, callbacks.onPickGameFolder, library::removeFolder, library::rescan, library::prepareTitle, library::launchTitle, library::consumeMessage)
            }
            composable(AppDestination.Play.route) {
                EmulationScreen(
                    hudState,
                    hudState.enabled,
                    onSurfaceAttached = { attached ->
                        posture.setSurfaceAttached(attached)
                        container.gamepadRouter.enabled = attached
                        // Leaving Play pauses the title (the surface is gone); coming back resumes only that pause.
                        if (attached) container.titlePauser.onPlayShown() else container.titlePauser.onPlayHidden()
                    },
                    emulation = emulationState,
                    onRefresh = emulation::refresh,
                    onStop = emulation::stop,
                    onViewport = posture::setViewport,
                    onSurface = posture::setSurface,
                    guestUi = container.guestUiInput,
                    driverBadge = driverState.registry.active?.let(DriverBadgeKind::of))
            }
            composable(AppDestination.Drivers.route) {
                DriverManagerScreen(
                    state = driverState,
                    onImport = { sha -> driverExpectedSha(sha); callbacks.onPickDriverZip() },
                    onUse = drivers::requestActivate,
                    onConfirmUnverified = drivers::confirmPendingActivation,
                    onCancelUnverified = drivers::cancelPendingActivation,
                    onDelete = drivers::delete,
                    onRollback = drivers::rollback,
                    onSysmemChange = drivers::setSysmemFallback,
                    onMessageShown = drivers::consumeMessage,
                    onUseDeviceDriver = drivers::selectDeviceDriver,
                    onRestartNow = callbacks.onRestartProcess,
                    onDismissRestart = drivers::dismissRestartPrompt,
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
                    onSustained30 = thermal::requestSustained30,
                    onConfirmSustained30 = thermal::confirmSustained30,
                    onCancelSustained30 = thermal::cancelSustained30,
                    nativeRuntime = nativeState,
                    nativeLive = nativeLive,
                    onExportDiagnostics = nativeDiagnostics::exportDiagnostics,
                    onOpenLicenses = licenses::open,
                )
                LicensesDialog(licensesState, onClose = licenses::close)
            }
        }
    }

    // One movable instance of the destinations, so entering or leaving tabletop moves the NavHost (and the game
    // SurfaceView inside it) between the two shells instead of disposing and recreating it.
    val latestDestinations by rememberUpdatedState(destinations)
    val movableDestinations = remember { movableContentOf { latestDestinations() } }

    Surface(Modifier.fillMaxSize().xeniaBackdrop(), color = Color.Transparent, contentColor = MaterialTheme.colorScheme.onBackground) {
        val flex = postureState.layout as? GameLayout.FlexSplit
        if (flex != null) {
            FlexShell(flex, current, navigate, movableDestinations)
        } else {
            // Play is fullscreen: no app navigation and no inset padding. Back returns to the library.
            val playing = current == AppDestination.Play
            Scaffold(containerColor = Color.Transparent, bottomBar = { if (compact && !playing) ShellNavigationBar(current, navigate) }) { inner ->
                Row(if (playing) Modifier.fillMaxSize() else Modifier.fillMaxSize().padding(inner)) {
                    if (!compact && !playing) ShellNavigationRail(current, navigate)
                    Box(Modifier.weight(1f), contentAlignment = Alignment.TopCenter) {
                        // Every screen but Play is capped at the design system's content max width.
                        val maxWidth = if (playing) Dp.Unspecified else XeniaSize.contentMaxWidth
                        Box(Modifier.widthIn(max = maxWidth)) { movableDestinations() }
                    }
                }
            }
        }
    }
}

/**
 * Flex (tabletop) shell: content above the hinge, the synthesised 32 dp safe band plus 8 dp clearance (an empty spacer,
 * so nothing focusable or readable can be there), and the controls and navigation bar below it (FR-FOLD-5, HANDOFF
 * answer 4). The column starts at window y = 0, so the planner's window pixels apply directly.
 */
@Composable
private fun FlexShell(
    flex: GameLayout.FlexSplit,
    current: AppDestination,
    navigate: (AppDestination) -> Unit,
    destinations: @Composable () -> Unit,
) {
    val density = LocalDensity.current
    val top = WindowInsets.systemBars.union(WindowInsets.displayCutout).only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)
    CompositionLocalProvider(LocalControlsBandTopPx provides flex.controls.topPx) {
        Column(Modifier.fillMaxSize()) {
            Box(Modifier.fillMaxWidth().height(with(density) { flex.game.heightPx.toDp() }).clipToBounds().windowInsetsPadding(top)) {
                destinations()
            }
            Spacer(Modifier.fillMaxWidth().height(with(density) { (flex.controls.topPx - flex.game.bottomPx).toDp() }))
            Column(Modifier.weight(1f).fillMaxWidth()) {
                Box(Modifier.weight(1f).fillMaxWidth()) {
                    if (current == AppDestination.Play) FlexControlsPane()
                }
                ShellNavigationBar(current, navigate)
            }
        }
    }
}

@Composable
private fun ShellNavigationBar(current: AppDestination, navigate: (AppDestination) -> Unit) {
    NavigationBar(Modifier.glassBar(), containerColor = Color.Transparent) {
        AppDestination.entries.forEach { d ->
            NavigationBarItem(
                selected = d == current,
                onClick = { navigate(d) },
                icon = { Icon(painterResource(d.iconRes), contentDescription = null) },
                modifier = Modifier.xeniaFocusRing(inset = true),
                label = { Text(d.label) },
                alwaysShowLabel = true,
                colors = glassNavigationBarItemColors(),
            )
        }
    }
}

@Composable
private fun ShellNavigationRail(current: AppDestination, navigate: (AppDestination) -> Unit) {
    NavigationRail(Modifier.glassBar(vertical = true), containerColor = Color.Transparent) {
        AppDestination.entries.forEach { d ->
            NavigationRailItem(
                selected = d == current,
                onClick = { navigate(d) },
                icon = { Icon(painterResource(d.iconRes), contentDescription = null) },
                modifier = Modifier.xeniaFocusRing(inset = true),
                label = { Text(d.label) },
                alwaysShowLabel = true,
                colors = glassNavigationRailItemColors(),
            )
        }
    }
}
