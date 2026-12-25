package com.xenia.fold7.nativebridge

import android.view.Surface
import com.xenia.fold7.core.DisplayText
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.Json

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

    /**
     * `xe_rt_set_fps_floor` (Sustained 30): 0 = off, else 60, 40, 30, 24 or 20; anything else is [XeStatus.INVALID_ARG].
     * [XeStatus.NOT_INITIALIZED] before the runtime is up. Applies from the next frame report and does not survive the process.
     */
    fun setFpsFloor(fps: Int): XeStatus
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
     * not match the ZIP is rejected natively with [XeStatus.DRIVER_SHA_MISMATCH]. This is the unpinned import: it never
     * makes a driver trusted, and importing a different package under an existing id fails with [XeStatus.INVALID_ARG]
     * (the reason is in `lastError`). Importing never selects the driver.
     */
    fun importZip(zipFd: Int, expectedSha256: String): DriverImportResult

    /**
     * `nativeDriverImportZipPinned(…, pinned = true)`: only for the bundled driver, with its manifest SHA-256. Same fd rule as
     * [importZip]; a blank [pinnedSha256] fails with [XeStatus.DRIVER_SHA_MISMATCH].
     */
    fun importPinnedZip(zipFd: Int, pinnedSha256: String): DriverImportResult

    fun list(): List<DriverInfo>

    fun selectActive(driverId: String): XeStatus

    fun delete(driverId: String): XeStatus

    /**
     * `xe_turnip_open_vulkan`: loads the driver through libadrenotools, once per process and before any title, and rolls the
     * active driver back to none natively on failure. [XeStatus.OK] does not mean Turnip is in use: [probeVulkanDriverJson]
     * decides that. The sysmem flag is recorded with the driver; `TU_DEBUG=sysmem` itself is exported once, by [RuntimeBridge.init].
     */
    fun openVulkan(driverId: String, nativeLibDir: String, enableSysmemFallback: Boolean): XeStatus

    /** `xe_rt_probe_vulkan_driver` JSON (parse with [VulkanDriverProbe.parse]); never while a title runs. */
    fun probeVulkanDriverJson(): String
}

/**
 * `xe_rt_probe_vulkan_driver` result (ADR-0013 contract section 1). The four numbers are the raw `uint32_t` values of
 * `VkPhysicalDeviceProperties`, held as [Long]. [errorCode] is set when native returned anything but OK.
 */
data class VulkanDriverProbe(
    val driverId: Long = 0,
    val driverName: String = "",
    val driverInfo: String = "",
    val driverVersion: Long = 0,
    val apiVersion: Long = 0,
    val vendorId: Long = 0,
    val deviceId: Long = 0,
    val deviceName: String = "",
    val customLoader: Boolean = false,
    val customRequested: String? = null,
    val matches: Boolean = false,
    val errorCode: Int? = null,
) {
    val status: XeStatus get() = errorCode?.let(XeStatus::fromCode) ?: XeStatus.OK

    /** Only the driver's own `driverID` proves Turnip; a non-null loader handle does not (the hook falls back silently). */
    val turnipActive: Boolean get() = errorCode == null && driverId == VK_DRIVER_ID_MESA_TURNIP

    /** False for a bare `{"error_code":N}`: the probe never reached a device. */
    val reportsDriver: Boolean get() = driverName.isNotEmpty()

    /** `VK_API_VERSION_*` decoding: "1.4.335". */
    val apiVersionText: String
        get() = "${(apiVersion shr 22) and 0x7F}.${(apiVersion shr 12) and 0x3FF}.${apiVersion and 0xFFF}"

    /** The session driver name of the contract: `<driver_name> (<driver_info>)`. */
    val sessionName: String get() = if (driverInfo.isBlank()) driverName else "$driverName ($driverInfo)"

    companion object {
        const val VK_DRIVER_ID_MESA_TURNIP = 18L

        private val json = Json { ignoreUnknownKeys = true }

        /**
         * Null for anything that is not a probe object: malformed JSON, or neither a driver nor an error code. The strings
         * come from the driver itself and are passed through [DisplayText.clean].
         */
        fun parse(raw: String): VulkanDriverProbe? {
            val o = try {
                json.decodeFromString(Wire.serializer(), raw)
            } catch (e: SerializationException) {
                return null
            } catch (e: IllegalArgumentException) {
                return null
            }
            val name = DisplayText.clean(o.driverName.orEmpty())
            if (o.errorCode == null && name.isEmpty()) return null
            return VulkanDriverProbe(
                o.driverId, name, DisplayText.clean(o.driverInfo.orEmpty()), o.driverVersion, o.apiVersion, o.vendorId, o.deviceId,
                DisplayText.clean(o.deviceName.orEmpty()), o.customLoader, o.customRequested?.let(DisplayText::clean), o.matches,
                o.errorCode,
            )
        }
    }

    @Serializable
    private data class Wire(
        @SerialName("driver_id") val driverId: Long = 0,
        @SerialName("driver_name") val driverName: String? = null,
        @SerialName("driver_info") val driverInfo: String? = null,
        @SerialName("driver_version") val driverVersion: Long = 0,
        @SerialName("api_version") val apiVersion: Long = 0,
        @SerialName("vendor_id") val vendorId: Long = 0,
        @SerialName("device_id") val deviceId: Long = 0,
        @SerialName("device_name") val deviceName: String? = null,
        @SerialName("custom_loader") val customLoader: Boolean = false,
        @SerialName("custom_requested") val customRequested: String? = null,
        val matches: Boolean = false,
        @SerialName("error_code") val errorCode: Int? = null,
    )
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
