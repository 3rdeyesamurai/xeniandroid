package com.xenia.fold7.nativebridge

import com.xenia.fold7.core.KeyValueStore
import com.xenia.fold7.drivers.DriverManagerViewModel
import com.xenia.fold7.thermal.ThermalViewModel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** What [RuntimeLifecycle.start] did about the selected Vulkan driver (ADR-0013 decision 3.3). */
sealed interface DriverStartup {
    /** No custom driver is selected: the device's own driver, nothing opened or probed. */
    data object DeviceDriver : DriverStartup

    /** The previous start with [driverId] ended before it was confirmed (a native crash): nothing opened this time. */
    data class CrashGuard(val driverId: String, val reason: String) : DriverStartup

    /** The probe reported Turnip (`driverID` 18). */
    data class Loaded(val driverId: String, val probe: VulkanDriverProbe) : DriverStartup

    /**
     * Open or probe refused; the device's own driver is in use. [probe] is what was found when the probe got that far.
     * [driverMapped] is true when the open succeeded, so the rejected driver's library stays mapped until the process ends.
     */
    data class Failed(
        val driverId: String,
        val status: XeStatus,
        val reason: String,
        val probe: VulkanDriverProbe?,
        val driverMapped: Boolean = false,
    ) : DriverStartup

    /**
     * Open or probe answered ALREADY_INITIALIZED: a Vulkan loader already existed in this process, so [driverId] was neither
     * loaded nor checked. The selection is kept and applies after a restart.
     */
    data class NotVerified(val driverId: String, val reason: String) : DriverStartup
}

/**
 * Owns `xe_rt_init` / `xe_rt_shutdown` for the process. Idempotent and thread-safe: [start] may be called from the Application
 * and the Activity, and an already-initialised runtime counts as running. The persisted active driver id and TU_DEBUG=sysmem
 * choice are handed to native at init so the telemetry session metadata matches the Drivers screen.
 *
 * [start] also loads the selected custom driver, once per process and before [running] is published, so no title can launch
 * first: open through libadrenotools, then probe, guarded by `driver.pendingId` against a driver that crashes the process.
 */
class RuntimeLifecycle(
    private val runtime: RuntimeBridge,
    private val appPrivateDir: String,
    private val cacheDir: String,
    private val store: KeyValueStore,
    private val drivers: DriverBridge,
    /** `ApplicationInfo.nativeLibraryDir`: where libadrenotools and its hook libraries were extracted at install. */
    private val nativeLibDir: String,
) {
    @Volatile
    var lastStatus: XeStatus? = null
        private set

    @Volatile
    var running: Boolean = false
        private set

    /**
     * True once [stop] saw [XeStatus.RESTART_REQUIRED] from `stopTitle`: the guest threads outlive the runtime, so the
     * process must end after the shutdown. The Android-facing caller does that; this class stays JVM-testable.
     */
    @Volatile
    var restartRequired: Boolean = false
        private set

    private val _driverStartup = MutableStateFlow<DriverStartup?>(null)

    /** Null until the first successful [start] has decided the driver; a Vulkan loader cannot change later in the process. */
    val driverStartup: StateFlow<DriverStartup?> = _driverStartup.asStateFlow()

    @Synchronized
    fun start(): XeStatus {
        if (running) return XeStatus.OK
        val requested = store.getString(DriverManagerViewModel.KEY_ACTIVE).orEmpty()
        val guarded = _driverStartup.value == null && requested.isNotEmpty() &&
            store.getString(DriverManagerViewModel.KEY_PENDING) == requested
        if (guarded) {
            store.putStringNow(DriverManagerViewModel.KEY_LAST_FAILURE, crashGuardMessage(requested))
            store.putStringNow(DriverManagerViewModel.KEY_ACTIVE, null)
            store.putStringNow(DriverManagerViewModel.KEY_PENDING, null)
        }
        val activeId = if (guarded) "" else requested
        val status = try {
            runtime.init(appPrivateDir, cacheDir, activeId, store.getBoolean(DriverManagerViewModel.KEY_SYSMEM, false))
        } catch (e: LinkageError) {
            XeStatus.UNSUPPORTED_PLATFORM_API
        }
        val up = status == XeStatus.OK || status == XeStatus.ALREADY_INITIALIZED
        lastStatus = status
        if (up) {
            // The stored governor choices are applied as soon as the runtime exists; neither survives the process natively.
            ignoringMissingLibrary { runtime.setThermalMode(store.getBoolean(ThermalViewModel.KEY_THERMAL_MODE, false)) }
            ignoringMissingLibrary { runtime.setFpsFloor(ThermalViewModel.fpsFloorFor(store.getBoolean(ThermalViewModel.KEY_SUSTAINED_30, false))) }
            if (_driverStartup.value == null) {
                _driverStartup.value = if (guarded) DriverStartup.CrashGuard(requested, crashGuardMessage(requested)) else startDriver(activeId)
            }
        }
        running = up
        return status
    }

    /** Stops any running title, then shuts the runtime down; sets [restartRequired] when the title could not be torn down. Safe to call when not running. */
    @Synchronized
    fun stop(): XeStatus {
        if (!running) return XeStatus.OK
        val status = try {
            if (runtime.stopTitle() == XeStatus.RESTART_REQUIRED) restartRequired = true
            runtime.shutdown()
        } catch (e: LinkageError) {
            XeStatus.UNSUPPORTED_PLATFORM_API
        }
        running = false
        lastStatus = status
        return status
    }

    private fun startDriver(id: String): DriverStartup {
        if (id.isEmpty()) {
            // Nothing was probed in this process, and an older failure no longer describes the driver in use.
            store.putStringNow(DriverManagerViewModel.KEY_PENDING, null)
            store.putString(DriverManagerViewModel.KEY_LAST_PROBE, null)
            store.putString(DriverManagerViewModel.KEY_LAST_FAILURE, null)
            return DriverStartup.DeviceDriver
        }
        // On disk before any driver code runs: if the process dies inside the open or the probe, the next start sees it.
        store.putStringNow(DriverManagerViewModel.KEY_PENDING, id)
        var rawProbe: String? = null
        val outcome = try {
            val open = drivers.openVulkan(id, nativeLibDir, store.getBoolean(DriverManagerViewModel.KEY_SYSMEM, false))
            when {
                open == XeStatus.ALREADY_INITIALIZED -> notVerified(id)
                !open.isOk -> failed(id, open, null)
                else -> {
                    rawProbe = drivers.probeVulkanDriverJson()
                    val probe = VulkanDriverProbe.parse(rawProbe)
                    when {
                        probe == null -> failed(id, XeStatus.INTERNAL_ERROR, null, "the Vulkan driver probe returned no result", mapped = true)
                        probe.status == XeStatus.ALREADY_INITIALIZED -> notVerified(id)
                        !probe.status.isOk -> failed(id, probe.status, probe.takeIf { it.reportsDriver }, mapped = true)
                        !probe.turnipActive -> failed(
                            id,
                            XeStatus.DRIVER_LOAD_FAILED,
                            probe,
                            "driver $id did not load: the Vulkan driver in use is \"${probe.driverName}\" (driverID ${probe.driverId}), not Turnip",
                            mapped = true,
                        )
                        else -> DriverStartup.Loaded(id, probe)
                    }
                }
            }
        } catch (e: LinkageError) {
            failed(id, XeStatus.UNSUPPORTED_PLATFORM_API, null, "this build's native library cannot load custom drivers")
        }
        when (outcome) {
            is DriverStartup.Loaded -> {
                store.putStringNow(DriverManagerViewModel.KEY_PENDING, null)
                store.putString(DriverManagerViewModel.KEY_LAST_FAILURE, null)
                store.putString(DriverManagerViewModel.KEY_LAST_PROBE, rawProbe)
            }
            is DriverStartup.Failed -> {
                store.putString(DriverManagerViewModel.KEY_LAST_FAILURE, outcome.reason)
                store.putString(DriverManagerViewModel.KEY_LAST_PROBE, rawProbe.takeIf { outcome.probe != null })
                store.putStringNow(DriverManagerViewModel.KEY_ACTIVE, null)
                store.putStringNow(DriverManagerViewModel.KEY_PENDING, null)
            }
            is DriverStartup.NotVerified -> {
                // KEY_ACTIVE stays: the driver did not fail, it was never tried.
                store.putStringNow(DriverManagerViewModel.KEY_PENDING, null)
                store.putString(DriverManagerViewModel.KEY_LAST_PROBE, null)
            }
            else -> Unit
        }
        return outcome
    }

    /** [reason] defaults to the runtime's own `xe_rt_last_error`, which names the cause. */
    private fun failed(
        id: String,
        status: XeStatus,
        probe: VulkanDriverProbe?,
        reason: String? = null,
        mapped: Boolean = false,
    ): DriverStartup.Failed {
        val why = reason ?: ignoringMissingLibrary { runtime.lastError() }.orEmpty().ifBlank { "driver $id did not load (${status.name})" }
        return DriverStartup.Failed(id, status, why, probe, mapped)
    }

    private fun notVerified(id: String) = DriverStartup.NotVerified(id, notVerifiedMessage(id))

    private inline fun <T> ignoringMissingLibrary(block: () -> T): T? = try {
        block()
    } catch (e: LinkageError) {
        null
    }

    companion object {
        const val CRASH_GUARD_PREFIX = "The app stopped while starting driver "

        /** ADR-0013 decision 3.3.1, verbatim. */
        fun crashGuardMessage(driverId: String) = "$CRASH_GUARD_PREFIX$driverId; the device's own driver is in use."

        fun notVerifiedMessage(driverId: String) =
            "Driver $driverId was not loaded or checked in this session because a Vulkan driver was already in use. " +
                "It stays selected and is tried after a restart."
    }
}
