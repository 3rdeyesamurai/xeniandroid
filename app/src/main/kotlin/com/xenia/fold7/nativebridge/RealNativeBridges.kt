package com.xenia.fold7.nativebridge

import com.xenia.fold7.input.ControllerMapping
import com.xenia.fold7.input.InputConfig
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json

/**
 * Adapters from the app-facing bridge interfaces to Backend's M1-M4 [NativeRuntime] via [NativeRuntimeApi].
 * They add no policy and swallow nothing: a [LinkageError] from the api propagates (callers such as [com.xenia.fold7.library.SafFdHandoff]
 * rely on that to close fds that never reached native). [NativeBridgesFactory.real] is only used after [NativeRuntimeLoader.load]
 * succeeded, so on a device the link error cannot happen, and on the JVM the fakes are used instead.
 */
class NativeSafVfsBridge(private val api: NativeRuntimeApi) : SafVfsBridge {
    override fun registerFd(uriKey: String, detachedFd: Int, sizeBytes: Long): XeStatus =
        api.registerSafFd(uriKey, detachedFd, sizeBytes)

    override fun unregisterFd(uriKey: String): XeStatus = api.unregisterSafFd(uriKey)

    /** `saf_resolve_handle`: the native handle for a registered key (negative when unknown). */
    fun resolveHandle(uriKey: String): Long = api.resolveSafHandle(uriKey)
}

class NativeRuntimeBridge(private val api: NativeRuntimeApi) : RuntimeBridge {
    override fun init(appPrivateDir: String, cacheDir: String, activeDriverId: String, tuDebugSysmem: Boolean): XeStatus =
        api.init(appPrivateDir, cacheDir, activeDriverId, tuDebugSysmem)

    override fun shutdown(): XeStatus = api.shutdown()

    override fun exportDiagnosticZip(outZipPath: String): XeStatus = api.exportDiagnosticZip(outZipPath)

    override fun launchTitle(uriKey: String, overrideToml: String): XeStatus = api.launchTitle(uriKey, overrideToml)

    override fun stopTitle(): XeStatus = api.stopTitle()

    override fun setPaused(paused: Boolean): XeStatus = api.setPaused(paused)

    override fun coreStatus(): Int = api.coreStatus()

    override fun lastError(): String = api.lastError()

    override fun updateSurface(update: SurfaceUpdate): XeStatus =
        api.updateSurface(update.surface, update.widthPx, update.heightPx, update.posture.code, update.flexSplitEnabled)

    override fun setThermalMode(enabled: Boolean): XeStatus = api.setThermalMode(enabled)

    override fun setFpsFloor(fps: Int): XeStatus = api.setFpsFloor(fps)
}

/**
 * `turnip_loader` control plane. Native ids are authoritative; JSON shapes are those emitted by `DriverManager::list_to_json`
 * and `xe_driver_import_zip_fd`: `status` is lower-case `verified|unverified|mismatch`, and a failed import is `{"error_code":-N}`.
 * Unknown or malformed rows are dropped, never guessed.
 */
class NativeDriverBridge(
    private val api: NativeRuntimeApi,
    /** Directory the driver ZIPs are extracted into (`<extractRoot>/<driver_id>/`); must be app-private. */
    private val extractRoot: String,
) : DriverBridge {
    override fun importZip(zipFd: Int, expectedSha256: String): DriverImportResult =
        importResult(api.driverImportZipJson(zipFd, expectedSha256.trim().lowercase(), extractRoot))

    override fun importPinnedZip(zipFd: Int, pinnedSha256: String): DriverImportResult =
        importResult(api.driverImportZipPinnedJson(zipFd, pinnedSha256.trim().lowercase(), extractRoot, pinned = true))

    private fun importResult(raw: String): DriverImportResult {
        val parsed = try {
            json.decodeFromString(ImportResponse.serializer(), raw)
        } catch (e: SerializationException) {
            return DriverImportResult(XeStatus.INTERNAL_ERROR, null)
        } catch (e: IllegalArgumentException) {
            return DriverImportResult(XeStatus.INTERNAL_ERROR, null)
        }
        parsed.errorCode?.let { return DriverImportResult(XeStatus.fromCode(it), null) }
        val id = parsed.driverId ?: return DriverImportResult(XeStatus.INTERNAL_ERROR, null)
        // The import JSON has no display name or Mesa commit; the registry row does.
        val row = list().firstOrNull { it.driverId == id }
        val info = DriverInfo(
            driverId = id,
            displayName = row?.displayName ?: id,
            sha256Hex = parsed.sha256.orEmpty(),
            mesaCommit = row?.mesaCommit.orEmpty(),
            status = parseStatus(parsed.status),
            isBundled = false,
        )
        return DriverImportResult(XeStatus.OK, info)
    }

    override fun list(): List<DriverInfo> {
        val rows = try {
            json.decodeFromString(ListSerializer(ListRow.serializer()), api.driverListJson())
        } catch (e: SerializationException) {
            return emptyList()
        } catch (e: IllegalArgumentException) {
            return emptyList()
        }
        return rows.mapNotNull { r ->
            val id = r.driverId ?: return@mapNotNull null
            DriverInfo(id, r.displayName ?: id, r.sha256.orEmpty(), r.mesaCommit.orEmpty(), parseStatus(r.status), r.bundled)
        }
    }

    override fun selectActive(driverId: String): XeStatus = api.driverSelect(driverId)

    override fun delete(driverId: String): XeStatus = api.driverDelete(driverId)

    override fun openVulkan(driverId: String, nativeLibDir: String, enableSysmemFallback: Boolean): XeStatus =
        api.openVulkanDriver(driverId, nativeLibDir, enableSysmemFallback)

    override fun probeVulkanDriverJson(): String = api.probeVulkanDriverJson()

    /** Anything that is not exactly `verified` or `unverified` is treated as the strictest status, Mismatch. */
    private fun parseStatus(s: String?): DriverVerifyStatus = when (s?.lowercase()) {
        "verified" -> DriverVerifyStatus.Verified
        "unverified" -> DriverVerifyStatus.Unverified
        else -> DriverVerifyStatus.Mismatch
    }

    @Serializable
    private data class ImportResponse(
        @SerialName("error_code") val errorCode: Int? = null,
        @SerialName("driver_id") val driverId: String? = null,
        val sha256: String? = null,
        val library: String? = null,
        val status: String? = null,
    )

    @Serializable
    private data class ListRow(
        @SerialName("driver_id") val driverId: String? = null,
        @SerialName("display_name") val displayName: String? = null,
        val sha256: String? = null,
        @SerialName("mesa_commit") val mesaCommit: String? = null,
        val library: String? = null,
        val status: String? = null,
        val bundled: Boolean = false,
        val active: Boolean = false,
    )

    private companion object {
        val json = Json { ignoreUnknownKeys = true }
    }
}

class NativeTelemetryBridge(private val api: NativeRuntimeApi) : TelemetryBridge {
    override fun snapshotHud(): HudSnapshotJson {
        val json = api.snapshotTelemetryHudJson()
        // The JNI layer returns "{}" when xe_tel_snapshot_hud fails.
        return if (json.isBlank() || json.trim() == "{}") HudSnapshotJson(XeStatus.INTERNAL_ERROR, null) else HudSnapshotJson(XeStatus.OK, json)
    }

    override fun export(outPath: String, format: TelemetryExportFormat): XeStatus = api.exportTelemetry(outPath, format.code)
}

/**
 * `xe_input_set_mapping` / `xe_input_set_deadzone` for player 0 (single-player v1). Applies every binding, unbinds (mask 0) any
 * key that the previous config bound and the new one no longer does, and returns the first non-OK status (all calls are still made).
 */
class NativeInputConfigBridge(
    private val api: NativeRuntimeApi,
    private val playerIdx: Int = 0,
) : InputConfigBridge {
    private var applied: Map<Int, Int> = emptyMap() // android key code -> xinput mask

    @Synchronized
    override fun applyConfig(config: InputConfig): XeStatus {
        val next = mappingToMasks(config.mapping)
        var first = XeStatus.OK
        fun note(s: XeStatus) {
            if (first == XeStatus.OK && s != XeStatus.OK) first = s
        }
        applied.keys.filter { it !in next }.forEach { note(api.setInputMapping(playerIdx, it, 0)) }
        next.forEach { (key, mask) -> note(api.setInputMapping(playerIdx, key, mask)) }
        note(api.setInputDeadzone(playerIdx, nativeDeadzone(config)))
        if (first == XeStatus.OK) applied = next
        return first
    }

    companion object {
        fun mappingToMasks(mapping: ControllerMapping): Map<Int, Int> =
            mapping.bindings.entries.associate { (button, key) -> key to button.mask }

        /** Native has one radial thumbstick deadzone per player: the larger stick value is used so neither stick drifts. */
        fun nativeDeadzone(config: InputConfig): Float =
            maxOf(config.deadzones.leftStick, config.deadzones.rightStick).coerceIn(0f, 0.95f)
    }
}

class NativeInputEventBridge(private val api: NativeRuntimeApi) : InputEventBridge {
    override fun pushKey(playerIdx: Int, keyCode: Int, pressed: Boolean): XeStatus = api.pushInputKey(playerIdx, keyCode, pressed)

    override fun pushMotion(playerIdx: Int, deviceId: Int, axes: MotionAxes): XeStatus = api.pushInputMotion(
        playerIdx, deviceId, axes.lx, axes.ly, axes.rx, axes.ry, axes.ltrigger, axes.rtrigger, axes.brake, axes.gas, axes.hatX, axes.hatY,
    )

    override fun setConnected(playerIdx: Int, connected: Boolean): XeStatus = api.setInputConnected(playerIdx, connected)
}

object NativeBridgesFactory {
    /** Bridges backed by the real native library. [driverExtractRoot] must be app-private storage. */
    fun real(api: NativeRuntimeApi, driverExtractRoot: String): NativeBridges = NativeBridges(
        saf = NativeSafVfsBridge(api),
        runtime = NativeRuntimeBridge(api),
        drivers = NativeDriverBridge(api, driverExtractRoot),
        telemetry = NativeTelemetryBridge(api),
        input = NativeInputConfigBridge(api),
        inputEvents = NativeInputEventBridge(api),
    )
}
