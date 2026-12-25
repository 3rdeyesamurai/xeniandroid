package com.xenia.fold7.nativebridge.fake

import android.view.Surface
import com.xenia.fold7.nativebridge.NativeRuntimeApi
import com.xenia.fold7.nativebridge.XeStatus

/**
 * JVM-safe [NativeRuntimeApi]: records every call and returns programmable results. It never loads a library, so unit tests
 * of the real bridge adapters (and of the app's fallback decisions) run without a device. Not a simulation of native behaviour.
 */
open class RecordingNativeRuntimeApi : NativeRuntimeApi {
    val calls = mutableListOf<String>()

    /** Status returned by every status-returning method unless overridden in [statusFor]. */
    var defaultStatus: XeStatus = XeStatus.OK
    val statusFor = mutableMapOf<String, XeStatus>()
    var listJson: String = "[]"
    var importJson: String = "{\"error_code\":-99}"
    var hudJson: String = "{}"

    /** What `nativeVulkanProbeDriver` returns; the default is the stub host's answer (CORE_NOT_LINKED). */
    var probeJson: String = "{\"error_code\":-18}"
    var coreStatusWord: Int = 0
    var lastErrorText: String = ""
    var safHandle: Long = -1
    var helloText: String = "hello_from_rust:recording"
    var pageSize: Long = 16384
    var headerSize: Long = 192
    var slotSize: Long = 64

    protected fun rec(name: String, vararg args: Any?): XeStatus {
        calls += if (args.isEmpty()) name else name + "(" + args.joinToString(",") { it.toString() } + ")"
        return statusFor[name] ?: defaultStatus
    }

    override fun hello(): String = helloText.also { calls += "hello" }

    override fun hostPageSizeBytes(): Long = pageSize

    override fun telemetryHeaderSizeBytes(): Long = headerSize

    override fun telemetrySlotSizeBytes(): Long = slotSize

    override fun init(appPrivateDir: String, cacheDir: String, activeDriverId: String, tuDebugSysmem: Boolean) =
        rec("init", appPrivateDir, cacheDir, activeDriverId, tuDebugSysmem)

    override fun shutdown() = rec("shutdown")

    override fun launchTitle(uriKey: String, overrideToml: String) = rec("launchTitle", uriKey, overrideToml)

    override fun stopTitle() = rec("stopTitle")

    override fun setPaused(paused: Boolean) = rec("setPaused", paused)

    override fun coreStatus(): Int = coreStatusWord.also { calls += "coreStatus" }

    override fun lastError(): String = lastErrorText.also { calls += "lastError" }

    override fun updateSurface(surface: Surface?, widthPx: Int, heightPx: Int, posture: Int, flexSplitEnabled: Boolean) =
        rec("updateSurface", surface != null, widthPx, heightPx, posture, flexSplitEnabled)

    override fun setThermalMode(enabled: Boolean) = rec("setThermalMode", enabled)

    override fun setFpsFloor(fps: Int) = rec("setFpsFloor", fps)

    override fun exportDiagnosticZip(outZipPath: String) = rec("exportDiagnosticZip", outZipPath)

    override fun flushPgoProfile(profrawPath: String) = rec("flushPgoProfile", profrawPath)

    override fun registerSafFd(uriKey: String, detachedFd: Int, sizeBytes: Long) = rec("registerSafFd", uriKey, detachedFd, sizeBytes)

    override fun unregisterSafFd(uriKey: String) = rec("unregisterSafFd", uriKey)

    override fun resolveSafHandle(uriKey: String): Long = safHandle.also { calls += "resolveSafHandle($uriKey)" }

    override fun pushInputMotion(
        playerIdx: Int,
        deviceId: Int,
        lx: Float,
        ly: Float,
        rx: Float,
        ry: Float,
        ltrigger: Float,
        rtrigger: Float,
        brake: Float,
        gas: Float,
        hatX: Float,
        hatY: Float,
    ) = rec("pushInputMotion", playerIdx, deviceId, lx, ly, rx, ry, ltrigger, rtrigger, brake, gas, hatX, hatY)

    override fun pushInputKey(playerIdx: Int, keyCode: Int, pressed: Boolean) = rec("pushInputKey", playerIdx, keyCode, pressed)

    override fun setInputMapping(playerIdx: Int, androidKeyCode: Int, xinputButtonMask: Int) =
        rec("setInputMapping", playerIdx, androidKeyCode, xinputButtonMask)

    override fun setInputDeadzone(playerIdx: Int, deadzone: Float) = rec("setInputDeadzone", playerIdx, deadzone)

    override fun setInputConnected(playerIdx: Int, connected: Boolean) = rec("setInputConnected", playerIdx, connected)

    override fun uiTouch(pointerId: Int, action: Int, x: Float, y: Float) =
        rec("uiTouch", pointerId, action, x, y)

    override fun uiKey(virtualKey: Int, down: Boolean) = rec("uiKey", virtualKey, down)

    override fun uiChar(utf16: Int) = rec("uiChar", utf16)

    var wantsText: Boolean = false

    override fun uiWantsText(): Boolean = wantsText.also { calls += "uiWantsText" }

    override fun driverListJson(): String = listJson.also { calls += "driverList" }

    override fun driverImportZipJson(detachedZipFd: Int, expectedSha256: String, extractRoot: String): String =
        importJson.also { calls += "driverImportZip($detachedZipFd,$expectedSha256,$extractRoot)" }

    override fun driverImportZipPinnedJson(detachedZipFd: Int, expectedSha256: String, extractRoot: String, pinned: Boolean): String =
        importJson.also { calls += "driverImportZipPinned($detachedZipFd,$expectedSha256,$extractRoot,$pinned)" }

    override fun driverSelect(driverId: String) = rec("driverSelect", driverId)

    override fun driverDelete(driverId: String) = rec("driverDelete", driverId)

    override fun openVulkanDriver(driverId: String, nativeLibDir: String, enableSysmemFallback: Boolean) =
        rec("openVulkanDriver", driverId, nativeLibDir, enableSysmemFallback)

    override fun probeVulkanDriverJson(): String = probeJson.also { calls += "probeVulkanDriver" }

    override fun snapshotTelemetryHudJson(): String = hudJson.also { calls += "snapshotHud" }

    override fun exportTelemetry(outPath: String, format: Int) = rec("exportTelemetry", outPath, format)
}

/** Behaves like a device where `libxenia_android_core.so` is missing: every call throws [UnsatisfiedLinkError]. */
class UnlinkedNativeRuntimeApi : RecordingNativeRuntimeApi() {
    private fun fail(): Nothing = throw UnsatisfiedLinkError("libxenia_android_core.so not found")

    override fun hello(): String = fail()
    override fun hostPageSizeBytes(): Long = fail()
    override fun telemetryHeaderSizeBytes(): Long = fail()
    override fun telemetrySlotSizeBytes(): Long = fail()
    override fun uiTouch(pointerId: Int, action: Int, x: Float, y: Float): XeStatus = fail()
    override fun uiKey(virtualKey: Int, down: Boolean): XeStatus = fail()
    override fun uiChar(utf16: Int): XeStatus = fail()
    override fun uiWantsText(): Boolean = fail()
}
