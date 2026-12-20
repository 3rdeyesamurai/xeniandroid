package com.xenia.fold7.nativebridge

import com.xenia.fold7.core.KeyValueStore
import com.xenia.fold7.drivers.DriverManagerViewModel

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
        return status
    }

    /** Stops any running title, then shuts the runtime down. Safe to call when not running. */
    @Synchronized
    fun stop(): XeStatus {
        if (!running) return XeStatus.OK
        val status = try {
            runtime.stopTitle()
            runtime.shutdown()
        } catch (e: LinkageError) {
            XeStatus.UNSUPPORTED_PLATFORM_API
        }
        running = false
        lastStatus = status
        return status
    }
}
