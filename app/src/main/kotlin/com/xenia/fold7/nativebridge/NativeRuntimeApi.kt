package com.xenia.fold7.nativebridge

import android.view.Surface

/**
 * Injectable seam over the `:emulator-core` JNI facade [NativeRuntime]. Every real bridge adapter in this package talks to
 * native code only through this interface, so the adapters are fully unit-testable on the JVM, where
 * `libxenia_android_core.so` cannot load. Method names and parameter lists mirror [NativeRuntime] one-to-one.
 *
 * [JniNativeRuntimeApi] is the only implementation that touches [NativeRuntime]; merely referencing that object loads the
 * `.so`, so it must only be constructed through [NativeRuntimeLoader.load].
 */
interface NativeRuntimeApi {
    fun hello(): String

    fun hostPageSizeBytes(): Long

    fun telemetryHeaderSizeBytes(): Long

    fun telemetrySlotSizeBytes(): Long

    // ---- lifecycle (lifecycle_jni.cpp / surface_jni.cpp) ----
    fun init(appPrivateDir: String, cacheDir: String, activeDriverId: String, tuDebugSysmem: Boolean): XeStatus

    fun shutdown(): XeStatus

    fun launchTitle(uriKey: String, overrideToml: String): XeStatus

    fun stopTitle(): XeStatus

    fun setPaused(paused: Boolean): XeStatus

    /** Raw `xe_rt_core_status`: bit 0x100 = core linked, low byte = host state (see [com.xenia.fold7.emulation.CoreStatus]). */
    fun coreStatus(): Int

    /** Most recent launch or setup failure, or "" when there is none. */
    fun lastError(): String

    fun updateSurface(surface: Surface?, widthPx: Int, heightPx: Int, posture: Int, flexSplitEnabled: Boolean): XeStatus

    fun setThermalMode(enabled: Boolean): XeStatus

    /** `xe_rt_set_fps_floor`: 0 = off, else a governor ladder rung (60, 40, 30, 24, 20). */
    fun setFpsFloor(fps: Int): XeStatus

    fun exportDiagnosticZip(outZipPath: String): XeStatus

    /** Writes `.profraw` counters in a `-PxeniaPgo=generate` build; OK and no write otherwise. */
    fun flushPgoProfile(profrawPath: String): XeStatus

    // ---- saf_vfs (saf_fd_jni.cpp) ----
    /** Ownership of [detachedFd] transfers to Rust; Rust closes it on every error path. */
    fun registerSafFd(uriKey: String, detachedFd: Int, sizeBytes: Long): XeStatus

    fun unregisterSafFd(uriKey: String): XeStatus

    fun resolveSafHandle(uriKey: String): Long

    // ---- input_mapper (input_ndk_bridge.cpp) ----
    @Suppress("LongParameterList")
    fun pushInputMotion(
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
    ): XeStatus

    fun pushInputKey(playerIdx: Int, keyCode: Int, pressed: Boolean): XeStatus

    /** `xinputButtonMask == 0` unbinds [androidKeyCode]. */
    fun setInputMapping(playerIdx: Int, androidKeyCode: Int, xinputButtonMask: Int): XeStatus

    /** Native clamps to [0.0, 0.95]. */
    fun setInputDeadzone(playerIdx: Int, deadzone: Float): XeStatus

    /** Marks the player slot connected or disconnected; disconnecting clears its state natively. */
    fun setInputConnected(playerIdx: Int, connected: Boolean): XeStatus

    /** Touch on the game surface for guest dialogs. [action]: 0 down, 1 up, 2 cancel, 3 move. */
    fun uiTouch(pointerId: Int, action: Int, x: Float, y: Float): XeStatus

    fun uiKey(virtualKey: Int, down: Boolean): XeStatus

    fun uiChar(utf16: Int): XeStatus

    /** True when a guest dialog has a text field focused. */
    fun uiWantsText(): Boolean

    // ---- turnip_loader (driver_jni.cpp) ----
    fun driverListJson(): String

    /** Returns the import JSON, or `{"error_code":-N}` on failure. Empty [expectedSha256] means "user import, unverified". */
    fun driverImportZipJson(detachedZipFd: Int, expectedSha256: String, extractRoot: String): String

    /** `nativeDriverImportZipPinned`: [pinned] marks the bundled driver checked against its manifest SHA-256. */
    fun driverImportZipPinnedJson(detachedZipFd: Int, expectedSha256: String, extractRoot: String, pinned: Boolean): String

    fun driverSelect(driverId: String): XeStatus

    fun driverDelete(driverId: String): XeStatus

    fun openVulkanDriver(driverId: String, nativeLibDir: String, enableSysmemFallback: Boolean): XeStatus

    /** `xe_rt_probe_vulkan_driver` JSON; carries `"error_code"` on failure. */
    fun probeVulkanDriverJson(): String

    // ---- telemetry_ring ----
    fun snapshotTelemetryHudJson(): String

    /** [format]: 0 = JSON, 1 = CSV (xe_tel_export). */
    fun exportTelemetry(outPath: String, format: Int): XeStatus
}

/** Delegates to the JNI facade. Touching [NativeRuntime] loads the `.so`; construct only via [NativeRuntimeLoader.load]. */
object JniNativeRuntimeApi : NativeRuntimeApi {
    override fun hello(): String = NativeRuntime.helloFromRust()

    override fun hostPageSizeBytes(): Long = NativeRuntime.hostPageSizeBytes()

    override fun telemetryHeaderSizeBytes(): Long = NativeRuntime.telemetryHeaderSizeBytes()

    override fun telemetrySlotSizeBytes(): Long = NativeRuntime.telemetrySlotSizeBytes()

    override fun init(appPrivateDir: String, cacheDir: String, activeDriverId: String, tuDebugSysmem: Boolean) =
        NativeRuntime.init(appPrivateDir, cacheDir, activeDriverId, tuDebugSysmem)

    override fun shutdown() = NativeRuntime.shutdown()

    override fun launchTitle(uriKey: String, overrideToml: String) = NativeRuntime.launchTitle(uriKey, overrideToml)

    override fun stopTitle() = NativeRuntime.stopTitle()

    override fun setPaused(paused: Boolean) = NativeRuntime.setPaused(paused)

    override fun coreStatus(): Int = NativeRuntime.coreStatus()

    override fun lastError(): String = NativeRuntime.lastError()

    override fun updateSurface(surface: Surface?, widthPx: Int, heightPx: Int, posture: Int, flexSplitEnabled: Boolean) =
        NativeRuntime.updateSurface(surface, widthPx, heightPx, posture, flexSplitEnabled)

    override fun setThermalMode(enabled: Boolean) = NativeRuntime.setThermalMode(enabled)

    override fun setFpsFloor(fps: Int) = NativeRuntime.setFpsFloor(fps)

    override fun exportDiagnosticZip(outZipPath: String) = NativeRuntime.exportDiagnosticZip(outZipPath)

    override fun flushPgoProfile(profrawPath: String) = NativeRuntime.flushPgoProfile(profrawPath)

    override fun registerSafFd(uriKey: String, detachedFd: Int, sizeBytes: Long) =
        NativeRuntime.registerSafFd(uriKey, detachedFd, sizeBytes)

    override fun unregisterSafFd(uriKey: String) = NativeRuntime.unregisterSafFd(uriKey)

    override fun resolveSafHandle(uriKey: String): Long = NativeRuntime.resolveSafHandle(uriKey)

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
    ) = NativeRuntime.pushInputMotion(playerIdx, deviceId, lx, ly, rx, ry, ltrigger, rtrigger, brake, gas, hatX, hatY)

    override fun pushInputKey(playerIdx: Int, keyCode: Int, pressed: Boolean) =
        NativeRuntime.pushInputKey(playerIdx, keyCode, pressed)

    override fun setInputMapping(playerIdx: Int, androidKeyCode: Int, xinputButtonMask: Int) =
        NativeRuntime.setInputMapping(playerIdx, androidKeyCode, xinputButtonMask)

    override fun setInputDeadzone(playerIdx: Int, deadzone: Float) = NativeRuntime.setInputDeadzone(playerIdx, deadzone)

    override fun setInputConnected(playerIdx: Int, connected: Boolean) = NativeRuntime.setInputConnected(playerIdx, connected)

    override fun uiTouch(pointerId: Int, action: Int, x: Float, y: Float) =
        NativeRuntime.uiTouch(pointerId, action, x, y)

    override fun uiKey(virtualKey: Int, down: Boolean) = NativeRuntime.uiKey(virtualKey, down)

    override fun uiChar(utf16: Int) = NativeRuntime.uiChar(utf16)

    override fun uiWantsText(): Boolean = NativeRuntime.uiWantsText()

    override fun driverListJson(): String = NativeRuntime.driverListJson()

    override fun driverImportZipJson(detachedZipFd: Int, expectedSha256: String, extractRoot: String): String =
        NativeRuntime.driverImportZipJson(detachedZipFd, expectedSha256, extractRoot)

    override fun driverImportZipPinnedJson(detachedZipFd: Int, expectedSha256: String, extractRoot: String, pinned: Boolean): String =
        NativeRuntime.driverImportZipPinnedJson(detachedZipFd, expectedSha256, extractRoot, pinned)

    override fun driverSelect(driverId: String) = NativeRuntime.driverSelect(driverId)

    override fun driverDelete(driverId: String) = NativeRuntime.driverDelete(driverId)

    override fun openVulkanDriver(driverId: String, nativeLibDir: String, enableSysmemFallback: Boolean) =
        NativeRuntime.openVulkanDriver(driverId, nativeLibDir, enableSysmemFallback)

    override fun probeVulkanDriverJson(): String = NativeRuntime.probeVulkanDriverJson()

    override fun snapshotTelemetryHudJson(): String = NativeRuntime.snapshotTelemetryHudJson()

    override fun exportTelemetry(outPath: String, format: Int) = NativeRuntime.exportTelemetry(outPath, format)
}

/**
 * Decides once whether the real native runtime is usable. A missing `.so` (JVM unit tests, wrong ABI) is data, not a crash:
 * [load] returns null and the caller falls back to the in-memory fakes. Linkage failures are swallowed here and nowhere else.
 */
object NativeRuntimeLoader {
    fun load(factory: () -> NativeRuntimeApi = { JniNativeRuntimeApi }): NativeRuntimeApi? = try {
        val api = factory()
        api.hello() // forces System.loadLibrary and one real call
        api
    } catch (e: LinkageError) { // UnsatisfiedLinkError, NoClassDefFoundError, ExceptionInInitializerError
        null
    } catch (e: RuntimeException) {
        null
    }
}
