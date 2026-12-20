package com.xenia.fold7.nativebridge

/**
 * Kotlin-side view of the Layer 5 JNI bridges (lifecycle_jni / surface_jni / saf_fd_jni / input_ndk_bridge).
 * The real implementations arrive with Backend M0/M1; until then [com.xenia.fold7.nativebridge.fake] supplies
 * deterministic fakes. Signatures follow docs/architecture/the contracts/ffi markdown files; anything not in the contract is
 * marked PROPOSED and must go through an arch/contract-* branch before native code implements it (AGENTS.md section 3).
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

/** Subset of `SurfaceUpdate`; the `ANativeWindow*` is obtained by surface_jni.cpp from the SurfaceView, not by Kotlin. */
data class SurfaceUpdate(
    val widthPx: Int,
    val heightPx: Int,
    val posture: FoldPosture,
    val flexSplitEnabled: Boolean,
)

/** `xenia-android-runtime` facade (core-runtime-and-memory.md section 1). */
interface RuntimeBridge {
    fun launchTitle(uriKey: String, overrideToml: String): XeStatus

    fun stopTitle(): XeStatus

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
    /** [zipFd] is a detached fd whose ownership transfers to Rust, same rule as [SafVfsBridge.registerFd]. */
    fun importZip(zipFd: Int, knownManifestJson: String): DriverImportResult

    fun list(): List<DriverInfo>

    fun selectActive(driverId: String): XeStatus

    fun delete(driverId: String): XeStatus

    /** `xe_turnip_open_vulkan`: sets/clears TU_DEBUG=sysmem, loads the driver, rolls back natively on failure. */
    fun openVulkan(driverId: String, nativeLibDir: String, enableSysmemFallback: Boolean): XeStatus
}

/** `xe_tel_snapshot_hud` (gpu-thermal-and-telemetry.md section 4); the JNI layer owns the output buffer. */
data class HudSnapshotJson(val status: XeStatus, val json: String?)

interface TelemetryBridge {
    fun snapshotHud(): HudSnapshotJson
}

/**
 * PROPOSED - not in the FFI contract. `input_mapper` has `xe_input_push_*` / `xe_input_poll_state` only; nothing lets the
 * shell push remapped bindings or deadzone curves (FR-INP-3, FR-INP-5). See the M0 report for the contract request.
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
)
