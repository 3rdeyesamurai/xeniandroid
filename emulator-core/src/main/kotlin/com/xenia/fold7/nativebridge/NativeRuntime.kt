package com.xenia.fold7.nativebridge

import android.view.Surface

/**
 * Unified panic-free FFI status codes matching docs/architecture/contracts/ffi/README.md.
 */
enum class XeStatus(val code: Int) {
    /** The title stopped; the process must restart before the next launch. */
    RESTART_REQUIRED(1),
    OK(0),
    INVALID_ARG(-1),
    NOT_INITIALIZED(-2),
    ALREADY_INITIALIZED(-3),
    OUT_OF_MEMORY(-4),
    IO_ERROR(-5),
    PERMISSION_DENIED(-6),
    JIT_WX_MAPPING_DENIED(-7),
    DRIVER_SHA_MISMATCH(-8),
    DRIVER_ZIP_UNSAFE(-9),
    DRIVER_ELF_INVALID(-10),
    DRIVER_LOAD_FAILED(-11),
    CACHE_CORRUPT(-12),
    CACHE_STORAGE_LOW(-13),
    RING_FULL(-14),
    RING_EMPTY(-15),
    AUDIO_STREAM_DISCONNECTED(-16),
    UNSUPPORTED_PLATFORM_API(-17),
    CORE_NOT_LINKED(-18),
    INTERNAL_ERROR(-99);

    companion object {
        fun fromCode(code: Int): XeStatus = entries.firstOrNull { it.code == code } ?: INTERNAL_ERROR
    }
}

/**
 * Thin JNI facade into libxenia_android_core.so (Layer 5 -> Layer 4 xenia-android-runtime).
 */
object NativeRuntime {
    init {
        System.loadLibrary("xenia_android_core")
    }

    fun helloFromRust(): String = nativeHelloFromRust()

    fun hostPageSizeBytes(): Long = nativeHostPageSize()

    fun telemetryHeaderSizeBytes(): Long = nativeTelemetryHeaderSize()

    fun telemetrySlotSizeBytes(): Long = nativeTelemetrySlotSize()

    fun init(
        appPrivateDir: String,
        cacheDir: String,
        activeDriverId: String,
        tuDebugSysmem: Boolean,
    ): XeStatus = XeStatus.fromCode(
        nativeRtInit(appPrivateDir, cacheDir, activeDriverId, tuDebugSysmem),
    )

    fun shutdown(): XeStatus = XeStatus.fromCode(nativeRtShutdown())

    fun launchTitle(uriKey: String, overrideToml: String = ""): XeStatus =
        XeStatus.fromCode(nativeRtLaunchTitle(uriKey, overrideToml))

    fun stopTitle(): XeStatus = XeStatus.fromCode(nativeRtStopTitle())

    fun setPaused(paused: Boolean): XeStatus = XeStatus.fromCode(nativeRtSetPaused(paused))

    /**
     * Bit 0x100 is set when the Xenia core is linked into the native library. The low byte is
     * the host state: 0 idle, 1 booting, 2 running, 3 paused, 4 stopping, 5 failed.
     */
    fun coreStatus(): Int = nativeRtCoreStatus()

    /** Most recent launch or setup failure, or "" when there is none. */
    fun lastError(): String = nativeRtLastError()

    fun updateSurface(
        surface: Surface?,
        widthPx: Int,
        heightPx: Int,
        posture: Int,
        flexSplitEnabled: Boolean,
    ): XeStatus = XeStatus.fromCode(
        nativeRtUpdateSurface(surface, widthPx, heightPx, posture, flexSplitEnabled),
    )

    fun setThermalMode(enabled: Boolean): XeStatus =
        XeStatus.fromCode(nativeRtSetThermalMode(enabled))

    /** Sustained 30: lowest frame cap the governor may return; 0 = off, else one of 60, 40, 30, 24, 20. */
    fun setFpsFloor(fps: Int): XeStatus = XeStatus.fromCode(nativeRtSetFpsFloor(fps))

    /**
     * `xe_rt_probe_vulkan_driver`: the probe JSON of the ADR-0013 contract, with `"error_code"` added on failure, or only
     * `{"error_code":N}` when nothing was written. The reason is in [lastError].
     */
    fun probeVulkanDriverJson(): String = nativeVulkanProbeDriver()

    fun exportDiagnosticZip(outZipPath: String): XeStatus =
        XeStatus.fromCode(nativeRtExportDiagnosticZip(outZipPath))

    /**
     * Writes the PGO counters of an instrumented build (`-PxeniaPgo=generate`) to [profrawPath]; LLVM expands `%p` to the
     * process id. Android kills processes without running `atexit`, so this is the only point the profile is written.
     * Returns OK without writing anything in a normal build.
     */
    fun flushPgoProfile(profrawPath: String): XeStatus =
        XeStatus.fromCode(nativeRtFlushPgoProfile(profrawPath))

    /**
     * Transfers POSIX FD ownership from ParcelFileDescriptor.detachFd() to Rust OwnedFd.
     * Rust closes detachedFd on all error paths; JVM must not close it after detachFd().
     */
    fun registerSafFd(uriKey: String, detachedFd: Int, sizeBytes: Long): XeStatus =
        XeStatus.fromCode(nativeSafRegisterFd(uriKey, detachedFd, sizeBytes))

    fun unregisterSafFd(uriKey: String): XeStatus =
        XeStatus.fromCode(nativeSafUnregisterFd(uriKey))

    fun resolveSafHandle(uriKey: String): Long = nativeSafResolveHandle(uriKey)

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
    ): XeStatus = XeStatus.fromCode(
        nativeInputPushMotion(
            playerIdx, deviceId, lx, ly, rx, ry, ltrigger, rtrigger, brake, gas, hatX, hatY,
        ),
    )

    fun pushInputKey(playerIdx: Int, keyCode: Int, pressed: Boolean): XeStatus =
        XeStatus.fromCode(nativeInputPushKey(playerIdx, keyCode, pressed))

    fun setInputMapping(playerIdx: Int, androidKeyCode: Int, xinputButtonMask: Int): XeStatus =
        XeStatus.fromCode(nativeInputSetMapping(playerIdx, androidKeyCode, xinputButtonMask))

    fun setInputDeadzone(playerIdx: Int, deadzone: Float): XeStatus =
        XeStatus.fromCode(nativeInputSetDeadzone(playerIdx, deadzone))

    /** Marks a player slot connected or disconnected; disconnecting clears its held state. */
    fun setInputConnected(playerIdx: Int, connected: Boolean): XeStatus =
        XeStatus.fromCode(nativeInputSetConnected(playerIdx, connected))

    /** Touch on the game surface for guest dialogs. [action]: 0 down, 1 up, 2 cancel, 3 move. */
    fun uiTouch(pointerId: Int, action: Int, x: Float, y: Float): XeStatus =
        XeStatus.fromCode(nativeUiTouch(pointerId, action, x, y))

    /** Windows/Xenia virtual-key press or release for a focused guest dialog. */
    fun uiKey(virtualKey: Int, down: Boolean): XeStatus =
        XeStatus.fromCode(nativeUiKey(virtualKey, down))

    /** One UTF-16 code unit for the focused guest-dialog text field. */
    fun uiChar(utf16: Int): XeStatus = XeStatus.fromCode(nativeUiChar(utf16))

    /** True when a guest dialog has a text field focused. Errors read as false. */
    fun uiWantsText(): Boolean = nativeUiWantsText() == 1

    fun driverListJson(): String = nativeDriverList()

    fun driverImportZipJson(
        detachedZipFd: Int,
        expectedSha256: String,
        extractRoot: String,
    ): String = nativeDriverImportZip(detachedZipFd, expectedSha256, extractRoot)

    /** [pinned] = true only for the bundled driver with its manifest SHA-256; a pinned import without a digest is refused. */
    fun driverImportZipPinnedJson(
        detachedZipFd: Int,
        expectedSha256: String,
        extractRoot: String,
        pinned: Boolean,
    ): String = nativeDriverImportZipPinned(detachedZipFd, expectedSha256, extractRoot, pinned)

    fun driverSelect(driverId: String): XeStatus =
        XeStatus.fromCode(nativeDriverSelect(driverId))

    fun driverDelete(driverId: String): XeStatus =
        XeStatus.fromCode(nativeDriverDelete(driverId))

    fun openVulkanDriver(
        driverId: String,
        nativeLibDir: String,
        enableSysmemFallback: Boolean,
    ): XeStatus = XeStatus.fromCode(
        nativeOpenVulkanDriver(driverId, nativeLibDir, enableSysmemFallback),
    )

    fun snapshotTelemetryHudJson(): String = nativeTelSnapshotHud()

    fun exportTelemetry(outPath: String, format: Int): XeStatus =
        XeStatus.fromCode(nativeTelExport(outPath, format))

    @JvmStatic private external fun nativeHelloFromRust(): String
    @JvmStatic private external fun nativeHostPageSize(): Long
    @JvmStatic private external fun nativeTelemetryHeaderSize(): Long
    @JvmStatic private external fun nativeTelemetrySlotSize(): Long
    @JvmStatic private external fun nativeRtInit(
        appDir: String,
        cacheDir: String,
        driverId: String,
        tuDebugSysmem: Boolean,
    ): Int
    @JvmStatic private external fun nativeRtShutdown(): Int
    @JvmStatic private external fun nativeRtLaunchTitle(uriKey: String, overrideToml: String): Int
    @JvmStatic private external fun nativeRtStopTitle(): Int
    @JvmStatic private external fun nativeRtSetPaused(paused: Boolean): Int
    @JvmStatic private external fun nativeRtCoreStatus(): Int
    @JvmStatic private external fun nativeRtLastError(): String
    @JvmStatic private external fun nativeInputSetConnected(playerIdx: Int, connected: Boolean): Int
    @JvmStatic private external fun nativeRtUpdateSurface(
        surface: Surface?,
        widthPx: Int,
        heightPx: Int,
        posture: Int,
        flexSplitEnabled: Boolean,
    ): Int
    @JvmStatic private external fun nativeRtSetThermalMode(enabled: Boolean): Int
    @JvmStatic private external fun nativeRtSetFpsFloor(fps: Int): Int
    @JvmStatic private external fun nativeVulkanProbeDriver(): String
    @JvmStatic private external fun nativeRtExportDiagnosticZip(outZipPath: String): Int
    @JvmStatic private external fun nativeRtFlushPgoProfile(profrawPath: String): Int
    @JvmStatic private external fun nativeSafRegisterFd(
        uriKey: String,
        detachedFd: Int,
        sizeBytes: Long,
    ): Int
    @JvmStatic private external fun nativeSafUnregisterFd(uriKey: String): Int
    @JvmStatic private external fun nativeSafResolveHandle(uriKey: String): Long
    @JvmStatic private external fun nativeInputPushMotion(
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
    ): Int
    @JvmStatic private external fun nativeInputPushKey(
        playerIdx: Int,
        keyCode: Int,
        pressed: Boolean,
    ): Int
    @JvmStatic private external fun nativeInputSetMapping(
        playerIdx: Int,
        androidKeyCode: Int,
        xinputButtonMask: Int,
    ): Int
    @JvmStatic private external fun nativeInputSetDeadzone(
        playerIdx: Int,
        deadzone: Float,
    ): Int
    @JvmStatic private external fun nativeUiTouch(
        pointerId: Int,
        action: Int,
        x: Float,
        y: Float,
    ): Int
    @JvmStatic private external fun nativeUiKey(virtualKey: Int, down: Boolean): Int
    @JvmStatic private external fun nativeUiChar(utf16: Int): Int
    @JvmStatic private external fun nativeUiWantsText(): Int
    @JvmStatic private external fun nativeDriverList(): String
    @JvmStatic private external fun nativeDriverImportZip(
        zipFd: Int,
        expectedSha256: String,
        extractRoot: String,
    ): String
    @JvmStatic private external fun nativeDriverImportZipPinned(
        zipFd: Int,
        expectedSha256: String,
        extractRoot: String,
        pinned: Boolean,
    ): String
    @JvmStatic private external fun nativeDriverSelect(driverId: String): Int
    @JvmStatic private external fun nativeDriverDelete(driverId: String): Int
    @JvmStatic private external fun nativeOpenVulkanDriver(
        driverId: String,
        nativeLibDir: String,
        enableSysmemFallback: Boolean,
    ): Int
    @JvmStatic private external fun nativeTelSnapshotHud(): String
    @JvmStatic private external fun nativeTelExport(outPath: String, format: Int): Int
}
