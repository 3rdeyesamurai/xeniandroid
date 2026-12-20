package com.xenia.fold7

import android.content.Context
import android.net.Uri
import android.os.Build
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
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
import com.xenia.fold7.nativebridge.NativeBridges
import com.xenia.fold7.nativebridge.NativeDiagnosticsViewModel
import com.xenia.fold7.nativebridge.NativeRuntimeProbe
import com.xenia.fold7.nativebridge.fake.FakeNativeBridges
import com.xenia.fold7.telemetry.HudViewModel
import com.xenia.fold7.telemetry.MockTelemetrySource
import com.xenia.fold7.telemetry.TelemetrySource
import com.xenia.fold7.thermal.BatteryPowerStateSource
import com.xenia.fold7.thermal.ThermalViewModel
import java.io.InputStream

/**
 * Manual dependency wiring. [bridges] stays on in-memory fakes until Backend's M1/M2 JNI endpoints (saf_vfs, turnip_loader,
 * input_mapper, telemetry_ring stream) exist; only the line that builds it changes then, plus [telemetrySource] switching to
 * `NativeTelemetrySource(bridges.telemetry)`.
 *
 * The one real native link today is :emulator-core's `NativeRuntime` (M0 hello/page-size/telemetry-layout calls). It is probed
 * through [nativeProbe], which degrades to "unavailable" where the `.so` cannot load (JVM unit tests), and is shown on the
 * Performance screen so the Kotlin -> JNI -> Rust link is visible on device.
 */
class AppContainer(
    private val context: Context,
    val bridges: NativeBridges = FakeNativeBridges.create(),
    val nativeProbe: NativeRuntimeProbe = NativeRuntimeProbe(),
) {
    val store: KeyValueStore = SharedPreferencesKeyValueStore(context)
    val gamepads: GamepadSource = InputManagerGamepadSource(context)
    val telemetrySource: TelemetrySource = MockTelemetrySource()

    private val treeGateway = ContentResolverTreeGateway(context)
    private val handoff = SafFdHandoff(ContentResolverFdSource(context), bridges.saf)
    private val manifest = ManifestProvider {
        context.assets.open(DRIVER_MANIFEST_ASSET).bufferedReader().use { it.readText() }
    }

    val viewModelFactory: ViewModelProvider.Factory = viewModelFactory {
        initializer { LibraryViewModel(treeGateway, DocumentsContractLister(context), handoff) }
        initializer { DriverManagerViewModel(bridges.drivers, manifest, store, context.applicationInfo.nativeLibraryDir) }
        initializer { PostureViewModel(bridges.runtime, store) }
        initializer { ThermalViewModel(bridges.runtime, store, BatteryPowerStateSource(context), Build.MANUFACTURER) }
        initializer { ControllerMapperViewModel(store, bridges.input) }
        initializer { HudViewModel(telemetrySource, store) }
        initializer { NativeDiagnosticsViewModel(nativeProbe) }
    }

    fun driverZipSource(uri: Uri): DriverZipSource = UriDriverZipSource(context, uri)

    companion object {
        const val DRIVER_MANIFEST_ASSET = "drivers/bundled-turnip-a8xx.manifest.json"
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
