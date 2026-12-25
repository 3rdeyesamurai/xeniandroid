package com.xenia.fold7.nativebridge.fake

import com.xenia.fold7.input.InputConfig
import com.xenia.fold7.nativebridge.DriverBridge
import com.xenia.fold7.nativebridge.DriverImportResult
import com.xenia.fold7.nativebridge.DriverInfo
import com.xenia.fold7.nativebridge.DriverVerifyStatus
import com.xenia.fold7.nativebridge.HudSnapshotJson
import com.xenia.fold7.nativebridge.InputConfigBridge
import com.xenia.fold7.nativebridge.InputEventBridge
import com.xenia.fold7.nativebridge.MotionAxes
import com.xenia.fold7.nativebridge.TelemetryExportFormat
import com.xenia.fold7.nativebridge.NativeBridges
import com.xenia.fold7.nativebridge.RuntimeBridge
import com.xenia.fold7.nativebridge.SafVfsBridge
import com.xenia.fold7.nativebridge.SurfaceUpdate
import com.xenia.fold7.nativebridge.TelemetryBridge
import com.xenia.fold7.nativebridge.XeStatus
import com.xenia.fold7.telemetry.MockTelemetryJson
import com.xenia.fold7.nativebridge.isOk

/**
 * In-memory stand-ins used until Backend's JNI bridges land (M0 requirement). They record calls so tests can assert
 * contract behaviour, and never touch real file descriptors or native code.
 */
class FakeSafVfsBridge(var registerStatus: XeStatus = XeStatus.OK) : SafVfsBridge {
    data class Registration(val uriKey: String, val fd: Int, val sizeBytes: Long)

    val registrations = mutableListOf<Registration>()
    val unregistered = mutableListOf<String>()

    override fun registerFd(uriKey: String, detachedFd: Int, sizeBytes: Long): XeStatus {
        registrations += Registration(uriKey, detachedFd, sizeBytes)
        return registerStatus
    }

    override fun unregisterFd(uriKey: String): XeStatus {
        unregistered += uriKey
        return XeStatus.OK
    }
}

private const val STATE_RUNNING = 2
private const val STATE_PAUSED = 3

class FakeRuntimeBridge : RuntimeBridge {
    val surfaceUpdates = mutableListOf<SurfaceUpdate>()
    val thermalModeCalls = mutableListOf<Boolean>()
    var thermalModeStatus: XeStatus = XeStatus.NOT_INITIALIZED
    var launched: String? = null
    var launchStatus: XeStatus = XeStatus.CORE_NOT_LINKED
    var stopStatus: XeStatus = XeStatus.OK
    var coreStatusWord: Int = 0
    var lastErrorText: String = ""
    val pausedCalls = mutableListOf<Boolean>()
    val launchRequests = mutableListOf<Pair<String, String>>()
    var initialised = false
    var initStatus: XeStatus = XeStatus.OK
    val diagnosticZips = mutableListOf<String>()

    override fun init(appPrivateDir: String, cacheDir: String, activeDriverId: String, tuDebugSysmem: Boolean): XeStatus {
        if (initStatus.isOk) initialised = true
        return initStatus
    }

    override fun shutdown(): XeStatus {
        initialised = false
        return XeStatus.OK
    }

    override fun exportDiagnosticZip(outZipPath: String): XeStatus {
        diagnosticZips += outZipPath
        return XeStatus.OK
    }

    override fun launchTitle(uriKey: String, overrideToml: String): XeStatus {
        launchRequests += uriKey to overrideToml
        if (launchStatus == XeStatus.OK) launched = uriKey
        return launchStatus
    }

    override fun stopTitle(): XeStatus {
        launched = null
        return stopStatus
    }

    /** Mirrors the host: a pause or resume is accepted only while the title is Running or Paused. */
    override fun setPaused(paused: Boolean): XeStatus {
        pausedCalls += paused
        val state = coreStatusWord and 0xFF
        return if (state == STATE_RUNNING || state == STATE_PAUSED) XeStatus.OK else XeStatus.NOT_INITIALIZED
    }

    override fun coreStatus(): Int = coreStatusWord

    override fun lastError(): String = lastErrorText

    override fun updateSurface(update: SurfaceUpdate): XeStatus {
        surfaceUpdates += update
        return XeStatus.OK
    }

    override fun setThermalMode(enabled: Boolean): XeStatus {
        thermalModeCalls += enabled
        return thermalModeStatus
    }

    val fpsFloorCalls = mutableListOf<Int>()
    var fpsFloorStatus: XeStatus = XeStatus.NOT_INITIALIZED

    override fun setFpsFloor(fps: Int): XeStatus {
        fpsFloorCalls += fps
        return fpsFloorStatus
    }
}

class FakeDriverBridge : DriverBridge {
    private val installed = mutableListOf<DriverInfo>()
    private var imports = 0

    /** Driver ids for which [openVulkan] fails with DriverLoadFailed (to exercise rollback). */
    val failingDriverIds = mutableSetOf<String>()
    var nextImportStatus: XeStatus = XeStatus.OK
    var selected: String? = null
    var lastSysmemFlag: Boolean? = null

    /** Expected digests passed to [importZip], in call order (empty string = none). */
    val importedExpectedSha = mutableListOf<String>()

    /** Digests passed to [importPinnedZip], in call order. */
    val pinnedImportSha = mutableListOf<String>()

    override fun importZip(zipFd: Int, expectedSha256: String): DriverImportResult {
        importedExpectedSha += expectedSha256
        return record(expectedSha256)
    }

    override fun importPinnedZip(zipFd: Int, pinnedSha256: String): DriverImportResult {
        pinnedImportSha += pinnedSha256
        if (pinnedSha256.isBlank()) return DriverImportResult(XeStatus.DRIVER_SHA_MISMATCH, null)
        return record(pinnedSha256)
    }

    private fun record(expectedSha256: String): DriverImportResult {
        if (!nextImportStatus.isOk) return DriverImportResult(nextImportStatus, null)
        imports++
        // The fake cannot read the fd, so it trusts a non-empty expected digest the way native would after hashing the ZIP
        // (the caller has already hashed the stream). Without one the import is Unverified with a blank digest.
        val verified = expectedSha256.isNotEmpty()
        val info = DriverInfo(
            "user-import-$imports",
            "Imported driver #$imports",
            expectedSha256,
            "",
            if (verified) DriverVerifyStatus.Verified else DriverVerifyStatus.Unverified,
            false,
        )
        installed += info
        return DriverImportResult(XeStatus.OK, info)
    }

    override fun list(): List<DriverInfo> = installed.toList()

    override fun selectActive(driverId: String): XeStatus {
        selected = driverId
        return XeStatus.OK
    }

    override fun delete(driverId: String): XeStatus = if (installed.removeAll { it.driverId == driverId }) XeStatus.OK else XeStatus.INVALID_ARG

    /** Every [openVulkan] driver id, in call order. */
    val openedDriverIds = mutableListOf<String>()

    /** What [probeVulkanDriverJson] returns; the default is the stub host's answer (CORE_NOT_LINKED). */
    var probeJson: String = "{\"error_code\":-18}"
    var probeCalls = 0

    override fun openVulkan(driverId: String, nativeLibDir: String, enableSysmemFallback: Boolean): XeStatus {
        openedDriverIds += driverId
        lastSysmemFlag = enableSysmemFallback
        return if (driverId in failingDriverIds) XeStatus.DRIVER_LOAD_FAILED else XeStatus.OK
    }

    override fun probeVulkanDriverJson(): String {
        probeCalls++
        return probeJson
    }
}

/** Serves [MockTelemetryJson] so the production parser and polling path run end to end. */
class FakeTelemetryBridge : TelemetryBridge {
    private var tick = 0L

    override fun snapshotHud(): HudSnapshotJson = HudSnapshotJson(XeStatus.OK, MockTelemetryJson.at(tick++))

    val exports = mutableListOf<Pair<String, TelemetryExportFormat>>()

    override fun export(outPath: String, format: TelemetryExportFormat): XeStatus {
        exports += outPath to format
        return XeStatus.OK
    }
}

class FakeInputEventBridge : InputEventBridge {
    val keys = mutableListOf<Triple<Int, Int, Boolean>>()
    val motions = mutableListOf<MotionAxes>()
    val connected = mutableListOf<Pair<Int, Boolean>>()

    override fun pushKey(playerIdx: Int, keyCode: Int, pressed: Boolean): XeStatus {
        keys += Triple(playerIdx, keyCode, pressed)
        return XeStatus.OK
    }

    override fun pushMotion(playerIdx: Int, deviceId: Int, axes: MotionAxes): XeStatus {
        motions += axes
        return XeStatus.OK
    }

    override fun setConnected(playerIdx: Int, connected: Boolean): XeStatus {
        this.connected += playerIdx to connected
        return XeStatus.OK
    }
}

class FakeInputConfigBridge : InputConfigBridge {
    val applied = mutableListOf<InputConfig>()

    override fun applyConfig(config: InputConfig): XeStatus {
        applied += config
        return XeStatus.OK
    }
}

object FakeNativeBridges {
    fun create(): NativeBridges = NativeBridges(
        saf = FakeSafVfsBridge(),
        runtime = FakeRuntimeBridge(),
        drivers = FakeDriverBridge(),
        telemetry = FakeTelemetryBridge(),
        input = FakeInputConfigBridge(),
        inputEvents = FakeInputEventBridge(),
    )
}
