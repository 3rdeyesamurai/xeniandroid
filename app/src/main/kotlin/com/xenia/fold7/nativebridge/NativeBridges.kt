package com.xenia.fold7.nativebridge

import android.view.Surface

/**
 * Kotlin-side view of the Layer 5 JNI bridges (lifecycle_jni / surface_jni / saf_fd_jni / driver_jni / input_ndk_bridge).
 * [NativeBridgesFactory.real] adapts Backend's M1-M4 [NativeRuntime] to these interfaces through the injectable
 * [NativeRuntimeApi]; [com.xenia.fold7.nativebridge.fake] supplies deterministic JVM-safe fakes for unit tests and for
 * devices where the `.so` cannot load. Signatures follow docs/architecture/contracts/ffi.
 */

/** `FoldPosture` from core-runtime-and-memory.md (cxx enum, values are ABI). */
enum class FoldPosture(val code: Int) { Cover(0), UnfoldedFlat(1), HalfOpenedFlex(2) }

/** `saf_vfs` (media-and-io.md section 2). */
interface SafVfsBridge {
    /**
     * Registers a detached SAF file descriptor. Ownership of [detachedFd] transfers to Rust (`OwnedFd`);
     * the JVM must never close it afterwards.
     */
    fun registerFd(uriKey: String, detachedFd: Int, sizeBytes: Long): XeStatus

    fun unregisterFd(uriKey: String): XeStatus
}

/**
 * `SurfaceUpdate`. [surface] is the SurfaceView's `Surface` (surface_jni.cpp turns it into the `ANativeWindow*`); null detaches
 * the window natively. Kotlin never rotates anything: native `currentTransform` is authoritative for pre-rotation.
 */
data class SurfaceUpdate(
    val widthPx: Int,
    val heightPx: Int,
    val posture: FoldPosture,
    val flexSplitEnabled: Boolean,
    val surface: Surface? = null,
)

/** `xenia-android-runtime` facade (core-runtime-and-memory.md section 1). */
interface RuntimeBridge {
    /** `xe_rt_init`. [XeStatus.ALREADY_INITIALIZED] is not an error for callers that only need "is up". */
    fun init(appPrivateDir: String, cacheDir: String, activeDriverId: String, tuDebugSysmem: Boolean): XeStatus

    fun shutdown(): XeStatus

    /** Writes a diagnostic ZIP (telemetry JSON + runtime info) to [outZipPath]. */
    fun exportDiagnosticZip(outZipPath: String): XeStatus

    fun launchTitle(uriKey: String, overrideToml: String): XeStatus

    /** Returns [XeStatus.RESTART_REQUIRED] once the title is quiesced; the caller then restarts the process. */
    fun stopTitle(): XeStatus

    fun setPaused(paused: Boolean): XeStatus

    /** Raw core status word; decode with [com.xenia.fold7.emulation.CoreStatus.decode]. */
    fun coreStatus(): Int

    /** Most recent launch or setup failure, or "" when there is none. */
    fun lastError(): String

    fun updateSurface(update: SurfaceUpdate): XeStatus

    /** `rt_set_thermal_mode`; returns [XeStatus.NOT_INITIALIZED] before the runtime is up. */
    fun setThermalMode(enabled: Boolean): XeStatus
}

/** `DriverVerifyStatus` (cxx enum, values are ABI): 0 Verified, 1 Unverified, 2 Mismatch. */
enum class DriverVerifyStatus(val code: Int) {
    Verified(0),
    Unverified(1),
    Mismatch(2),
    ;

    companion object {
        fun fromCode(code: Int): DriverVerifyStatus = entries.firstOrNull { it.code == code } ?: Mismatch
    }
}

/** `DriverInfo` (gpu-thermal-and-telemetry.md section 1). */
data class DriverInfo(
    val driverId: String,
    val displayName: String,
    val sha256Hex: String,
    val mesaCommit: String,
    val status: DriverVerifyStatus,
    val isBundled: Boolean,
)

data class DriverImportResult(val status: XeStatus, val info: DriverInfo?)

/** `turnip_loader` control-plane (gpu-thermal-and-telemetry.md section 1). */
interface DriverBridge {
    /**
     * [zipFd] is a detached fd whose ownership transfers to Rust, same rule as [SafVfsBridge.registerFd].
     * [expectedSha256] empty means "user import, no expected digest" (native reports Unverified); a non-empty value that does
     * not match the ZIP is rejected natively with [XeStatus.DRIVER_SHA_MISMATCH]; a match is Verified.
     */
    fun importZip(zipFd: Int, expectedSha256: String): DriverImportResult

    fun list(): List<DriverInfo>

    fun selectActive(driverId: String): XeStatus

    fun delete(driverId: String): XeStatus

    /**
     * `xe_turnip_open_vulkan`: loads the driver and rolls back natively on failure. The sysmem flag is
     * recorded with the driver; `TU_DEBUG=sysmem` itself is exported once, by [RuntimeBridge.init].
     */
    fun openVulkan(driverId: String, nativeLibDir: String, enableSysmemFallback: Boolean): XeStatus
}

/** `xe_tel_snapshot_hud` (gpu-thermal-and-telemetry.md section 4); the JNI layer owns the output buffer. */
data class HudSnapshotJson(val status: XeStatus, val json: String?)

interface TelemetryBridge {
    fun snapshotHud(): HudSnapshotJson

    /** `xe_tel_export` to [outPath] in the given format. */
    fun export(outPath: String, format: TelemetryExportFormat): XeStatus
}

/** `xe_tel_export` format byte. */
enum class TelemetryExportFormat(val code: Int) { Json(0), Csv(1) }

/** Gamepad events to `input_mapper` (`xe_input_push_key` / `xe_input_push_motion`). */
interface InputEventBridge {
    fun pushKey(playerIdx: Int, keyCode: Int, pressed: Boolean): XeStatus

    fun pushMotion(playerIdx: Int, deviceId: Int, axes: MotionAxes): XeStatus

    /** `xe_input_set_connected`; disconnecting clears the slot's buttons and sticks natively. */
    fun setConnected(playerIdx: Int, connected: Boolean): XeStatus
}

/** The twelve raw axes of `XeRawMotionAxes`, in the units Android reports them (sticks -1..1, y down positive). */
data class MotionAxes(
    val lx: Float,
    val ly: Float,
    val rx: Float,
    val ry: Float,
    val ltrigger: Float,
    val rtrigger: Float,
    val brake: Float,
    val gas: Float,
    val hatX: Float,
    val hatY: Float,
)

/**
 * Pushes remapped bindings and the deadzone to `input_mapper` (`xe_input_set_mapping` / `xe_input_set_deadzone`, M2 `input_jni`).
 * The native deadzone is one radial value per player, so the stick deadzones are folded into one (see the real adapter).
 */
interface InputConfigBridge {
    fun applyConfig(config: com.xenia.fold7.input.InputConfig): XeStatus
}

/** Everything the shell needs from native code, injectable so the UI is testable without a .so. */
data class NativeBridges(
    val saf: SafVfsBridge,
    val runtime: RuntimeBridge,
    val drivers: DriverBridge,
    val telemetry: TelemetryBridge,
    val input: InputConfigBridge,
    val inputEvents: InputEventBridge = NoopInputEventBridge,
)

/** Used where no native input path exists (fakes in unit tests). */
object NoopInputEventBridge : InputEventBridge {
    override fun pushKey(playerIdx: Int, keyCode: Int, pressed: Boolean): XeStatus = XeStatus.NOT_INITIALIZED

    override fun pushMotion(playerIdx: Int, deviceId: Int, axes: MotionAxes): XeStatus = XeStatus.NOT_INITIALIZED

    override fun setConnected(playerIdx: Int, connected: Boolean): XeStatus = XeStatus.NOT_INITIALIZED
}
