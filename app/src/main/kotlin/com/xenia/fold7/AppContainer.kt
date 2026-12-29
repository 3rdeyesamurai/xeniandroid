package com.xenia.fold7

import android.content.Context
import android.content.pm.ApplicationInfo
import android.net.Uri
import android.os.Build
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import com.xenia.fold7.about.LicensesViewModel
import com.xenia.fold7.core.KeyValueStore
import com.xenia.fold7.core.SharedPreferencesKeyValueStore
import com.xenia.fold7.drivers.DriverManagerViewModel
import com.xenia.fold7.drivers.DriverZipSource
import com.xenia.fold7.drivers.ManifestProvider
import com.xenia.fold7.fold.PostureViewModel
import com.xenia.fold7.input.ControllerMapperViewModel
import com.xenia.fold7.input.GamepadSource
import com.xenia.fold7.input.InputManagerGamepadSource
import com.xenia.fold7.library.ContentResolverFdSource
import com.xenia.fold7.library.ContentResolverTreeGateway
import com.xenia.fold7.library.DocumentsContractLister
import com.xenia.fold7.library.LibraryViewModel
import com.xenia.fold7.library.SafFdHandoff
import com.xenia.fold7.drivers.AssetBundledDriverAssets
import com.xenia.fold7.emulation.AssetProfileSource
import com.xenia.fold7.emulation.EmulationViewModel
import com.xenia.fold7.emulation.TitlePauser
import com.xenia.fold7.emulation.TitleLauncher
import com.xenia.fold7.input.GamepadEventRouter
import com.xenia.fold7.nativebridge.DriverStartup
import com.xenia.fold7.nativebridge.NativeBridges
import com.xenia.fold7.nativebridge.NativeBridgesFactory
import com.xenia.fold7.nativebridge.NativeFallbackPolicy
import com.xenia.fold7.nativebridge.NativeDiagnosticsViewModel
import com.xenia.fold7.nativebridge.NativeRuntimeApi
import com.xenia.fold7.nativebridge.NativeRuntimeLoader
import com.xenia.fold7.nativebridge.NativeRuntimeProbe
import com.xenia.fold7.nativebridge.PgoLifecycleHook
import com.xenia.fold7.nativebridge.RuntimeLifecycle
import com.xenia.fold7.nativebridge.fake.FakeNativeBridges
import com.xenia.fold7.telemetry.DeviceKind
import com.xenia.fold7.telemetry.HudViewModel
import com.xenia.fold7.telemetry.MockTelemetrySource
import com.xenia.fold7.telemetry.NativeSessionInfo
import com.xenia.fold7.telemetry.NativeTelemetrySource
import com.xenia.fold7.telemetry.TelemetrySource
import java.io.File
import com.xenia.fold7.thermal.BatteryPowerStateSource
import com.xenia.fold7.thermal.ThermalViewModel
import java.io.InputStream
import kotlinx.coroutines.flow.map

/**
 * Manual dependency wiring. When `libxenia_android_core.so` loads, every bridge is backed by Backend's real M1-M4 JNI facade
 * ([NativeBridgesFactory.real]) and the HUD reads the native telemetry ring; when it cannot load (JVM, wrong ABI) the whole
 * set falls back to the in-memory fakes and the HUD to the labelled simulated stream, so the shell never crashes on a
 * missing library. [nativeApi] is injectable for tests.
 */
class AppContainer(
    private val context: Context,
    private val nativeApi: NativeRuntimeApi? = NativeRuntimeLoader.load(),
    debuggable: Boolean = (context.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE) != 0,
) {
    /** A release build whose native library did not load must show a blocking error, not run on the fakes. */
    val nativeBlocked: Boolean = NativeFallbackPolicy.mustBlock(nativeApi != null, debuggable)

    /** True when the real native library is in use (bridges, telemetry source and diagnostics are all real). */
    val usesRealNative: Boolean = nativeApi != null

    val store: KeyValueStore = SharedPreferencesKeyValueStore(context)
    val bridges: NativeBridges = nativeApi
        ?.let { NativeBridgesFactory.real(it, File(context.filesDir, "drivers").absolutePath) }
        ?: FakeNativeBridges.create()
    val nativeProbe: NativeRuntimeProbe = NativeRuntimeProbe { nativeApi ?: throw UnsatisfiedLinkError("libxenia_android_core.so did not load") }
    val runtimeLifecycle = RuntimeLifecycle(
        bridges.runtime,
        context.filesDir.absolutePath,
        // Not cacheDir: Android empties that while storage is low, and a title then recompiles every shader as it plays.
        context.noBackupFilesDir.absolutePath,
        store,
        bridges.drivers,
        context.applicationInfo.nativeLibraryDir,
    )
    val gamepadRouter = GamepadEventRouter(bridges.inputEvents)
    val guestUiInput = com.xenia.fold7.emulation.GuestUiInput(nativeApi)
    val gamepads: GamepadSource = InputManagerGamepadSource(context)
    private val pausePoller = java.util.concurrent.Executors.newSingleThreadScheduledExecutor { r -> Thread(r, "xenia-pause-poll").apply { isDaemon = true } }
    val titlePauser = TitlePauser(bridges.runtime) { task -> pausePoller.schedule(task, PAUSE_POLL_MS, java.util.concurrent.TimeUnit.MILLISECONDS) }
    private val titleLauncher = TitleLauncher(
        bridges.runtime,
        AssetProfileSource(context.assets),
        File(context.filesDir, "xenia/config"),
        driverReady = { runtimeLifecycle.driverStartup.value != null },
    )

    /** Native ring when linked (badge ON-DEVICE only for real frames on a physical device); otherwise the SIMULATED stream. */
    val telemetrySource: TelemetrySource = if (nativeApi != null) {
        NativeTelemetrySource(
            bridges.telemetry,
            sessionInfo = {
                NativeSessionInfo(
                    // The probe names the driver that actually answered; without one, the selection is all that is known.
                    driverName = (runtimeLifecycle.driverStartup.value as? DriverStartup.Loaded)?.probe?.sessionName
                        ?: store.getString(DriverManagerViewModel.KEY_ACTIVE) ?: "none",
                    driverStatus = "Unverified", // the HUD shows the driver registry's badge, which is authoritative
                    hostPageSizeBytes = nativeApi.hostPageSizeBytes().toInt(),
                    tuDebugSysmem = store.getBoolean(DriverManagerViewModel.KEY_SYSMEM, false),
                )
            },
            physicalDevice = DeviceKind.isPhysicalDevice(Build.FINGERPRINT, Build.HARDWARE, Build.PRODUCT),
        )
    } else {
        MockTelemetrySource()
    }

    private val lifecycleExecutor = java.util.concurrent.Executors.newSingleThreadExecutor { r -> Thread(r, "xenia-runtime-lifecycle").apply { isDaemon = true } }

    /** `xe_rt_init` off the main thread (idempotent). Ordered with [stopRuntimeAsync] on a single thread. */
    fun startRuntimeAsync() {
        lifecycleExecutor.execute { runtimeLifecycle.start() }
    }

    /** Stops the title and the runtime; when the guest could not be torn down the process ends, so the next launch starts clean. */
    fun stopRuntimeAsync() {
        lifecycleExecutor.execute {
            runtimeLifecycle.stop()
            if (runtimeLifecycle.restartRequired) android.os.Process.killProcess(android.os.Process.myPid())
        }
    }

    /** The profile is app-private (`%p` = process id), so pulling it needs `run-as`: the `.pgo` build is debuggable. */
    val pgoHook = PgoLifecycleHook(nativeApi, File(context.filesDir, "xenia-pgo-%p.profraw").absolutePath) {
        android.util.Log.w("XeniaPgo", it)
    }

    private fun diagnosticZipPath(): String {
        val dir = context.getExternalFilesDir("diagnostics") ?: File(context.filesDir, "diagnostics")
        if (!dir.isDirectory && !dir.mkdirs()) return ""
        return File(dir, "xenia-diagnostics-${System.currentTimeMillis()}.zip").absolutePath
    }

    private val treeGateway = ContentResolverTreeGateway(context)
    private val handoff = SafFdHandoff(ContentResolverFdSource(context), bridges.saf)
    private val manifest = ManifestProvider {
        context.assets.open(DRIVER_MANIFEST_ASSET).bufferedReader().use { it.readText() }
    }

    val viewModelFactory: ViewModelProvider.Factory = viewModelFactory {
        initializer {
            LibraryViewModel(
                treeGateway,
                DocumentsContractLister(context),
                handoff,
                launcher = titleLauncher,
                localGamesDir = context.getExternalFilesDir("games"),
                driverReady = runtimeLifecycle.driverStartup.map { it != null },
            )
        }
        initializer { EmulationViewModel(bridges.runtime) }
        initializer {
            DriverManagerViewModel(
                bridges.drivers,
                manifest,
                store,
                bundledAssets = AssetBundledDriverAssets(context),
                lastError = bridges.runtime::lastError,
                driverStartup = runtimeLifecycle.driverStartup,
                log = { android.util.Log.w("XeniaDrivers", it) },
            )
        }
        initializer { PostureViewModel(bridges.runtime, store) }
        initializer { ThermalViewModel(bridges.runtime, store, BatteryPowerStateSource(context), Build.MANUFACTURER) }
        initializer { ControllerMapperViewModel(store, bridges.input) }
        initializer { HudViewModel(telemetrySource, store) }
        initializer {
            LicensesViewModel({ context.assets.open(LicensesViewModel.LICENSES_ASSET).bufferedReader().use { it.readText() } })
        }
        initializer {
            NativeDiagnosticsViewModel(
                nativeProbe,
                lifecycle = runtimeLifecycle,
                bridges = if (usesRealNative) bridges else null,
                diagnosticZipPath = ::diagnosticZipPath,
            )
        }
    }

    fun driverZipSource(uri: Uri): DriverZipSource = UriDriverZipSource(context, uri)

    companion object {
        const val DRIVER_MANIFEST_ASSET = "drivers/driver-manifest.json"
        private const val PAUSE_POLL_MS = 250L
    }
}

/** SAF-picked driver ZIP: streamed for hashing, then a fresh read-only fd is detached for native. */
private class UriDriverZipSource(private val context: Context, private val uri: Uri) : DriverZipSource {
    override val displayName: String
        get() = uri.lastPathSegment?.substringAfterLast('/') ?: "driver.zip"

    override fun openStream(): InputStream =
        context.contentResolver.openInputStream(uri) ?: throw java.io.IOException("provider returned no stream")

    override fun openDetachedFd(): Int {
        val pfd = context.contentResolver.openFileDescriptor(uri, "r") ?: throw java.io.IOException("provider returned no fd")
        return pfd.detachFd()
    }
}
