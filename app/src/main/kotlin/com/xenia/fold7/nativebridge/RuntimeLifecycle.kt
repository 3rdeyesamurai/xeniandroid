package com.xenia.fold7.nativebridge

import com.xenia.fold7.core.KeyValueStore
import com.xenia.fold7.drivers.DriverManagerViewModel
import com.xenia.fold7.thermal.ThermalViewModel

/**
 * Owns `xe_rt_init` / `xe_rt_shutdown` for the process. Idempotent and thread-safe: [start] may be called from the Application
 * and the Activity, and an already-initialised runtime counts as running. The persisted active driver id and TU_DEBUG=sysmem
 * choice are handed to native at init so the telemetry session metadata matches the Drivers screen.
 */
class RuntimeLifecycle(
    private val runtime: RuntimeBridge,
    private val appPrivateDir: String,
    private val cacheDir: String,
    private val store: KeyValueStore,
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

    @Synchronized
    fun start(): XeStatus {
        if (running) return XeStatus.OK
        val status = try {
            runtime.init(
                appPrivateDir,
                cacheDir,
                store.getString(DriverManagerViewModel.KEY_ACTIVE).orEmpty(),
                store.getBoolean(DriverManagerViewModel.KEY_SYSMEM, false),
            )
        } catch (e: LinkageError) {
            XeStatus.UNSUPPORTED_PLATFORM_API
        }
        running = status == XeStatus.OK || status == XeStatus.ALREADY_INITIALIZED
        lastStatus = status
        // The stored Thermal Mode choice is applied to the governor as soon as the runtime exists.
        if (running) {
            try {
                runtime.setThermalMode(store.getBoolean(ThermalViewModel.KEY_THERMAL_MODE, false))
            } catch (e: LinkageError) {
                // The library vanished between init and this call; lastStatus already reports init.
            }
        }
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
}
