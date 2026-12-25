package com.xenia.fold7.drivers

import com.xenia.fold7.nativebridge.DriverInfo
import com.xenia.fold7.nativebridge.DriverVerifyStatus

/** A null [toDriverId] means the device's own Vulkan driver. */
data class RollbackEvent(val fromDriverId: String, val toDriverId: String?, val reason: String) {
    val summary: String get() = "$fromDriverId \u2192 ${toDriverId ?: "device driver"} ($reason)"
}

/**
 * Immutable driver-manager state machine (FR-DRV-5/6). It mirrors, and never replaces, native `turnip_loader` state:
 * natives return the authoritative list and perform the actual rollback; this keeps the UI and the persisted
 * pointers consistent and testable.
 *
 * Invariants: a [DriverVerifyStatus.Mismatch] driver can never be active or last-known-good; the bundled driver
 * cannot be deleted; [activeId] and [lastKnownGoodId] always reference a listed driver or are null.
 */
data class DriverRegistry(
    val drivers: List<DriverInfo> = emptyList(),
    val activeId: String? = null,
    val lastKnownGoodId: String? = null,
    val sysmemFallback: Boolean = false,
    val lastRollback: RollbackEvent? = null,
) {
    sealed interface Change {
        data class Updated(val registry: DriverRegistry) : Change

        data class Rejected(val reason: String) : Change
    }

    fun find(id: String): DriverInfo? = drivers.firstOrNull { it.driverId == id }

    val active: DriverInfo? get() = activeId?.let(::find)

    fun withDrivers(list: List<DriverInfo>): DriverRegistry {
        val ids = list.map { it.driverId }.toSet()
        return copy(
            drivers = list,
            activeId = activeId?.takeIf { it in ids },
            lastKnownGoodId = lastKnownGoodId?.takeIf { it in ids },
        )
    }

    fun add(info: DriverInfo): Change {
        if (info.status == DriverVerifyStatus.Mismatch) return Change.Rejected("${info.displayName}: SHA-256 mismatch, import blocked")
        if (find(info.driverId) != null) return Change.Rejected("${info.driverId} is already installed")
        return Change.Updated(copy(drivers = drivers + info))
    }

    fun select(id: String): Change {
        val info = find(id) ?: return Change.Rejected("Unknown driver $id")
        if (info.status == DriverVerifyStatus.Mismatch) return Change.Rejected("${info.displayName} is blocked (SHA-256 mismatch)")
        return Change.Updated(copy(activeId = id))
    }

    /** Vulkan came up on [id]: it becomes the rollback target. */
    fun onInitSuccess(id: String): Change {
        val info = find(id) ?: return Change.Rejected("Unknown driver $id")
        if (info.status == DriverVerifyStatus.Mismatch) return Change.Rejected("Blocked driver cannot be known-good")
        return Change.Updated(copy(activeId = id, lastKnownGoodId = id, lastRollback = null))
    }

    /**
     * Loader error, failed probe or init crash on [id]: the device's own driver takes over (ADR-0013 decision 3.4). The last
     * known-good driver stays available for a manual rollback but is not loaded automatically.
     */
    fun onInitFailure(id: String, reason: String): DriverRegistry {
        if (activeId != id) return copy(lastRollback = RollbackEvent(id, activeId, reason))
        return copy(activeId = null, lastRollback = RollbackEvent(id, null, reason))
    }

    /** Deleting the active driver selects the device's own driver, never another custom one. */
    fun delete(id: String): Change {
        val info = find(id) ?: return Change.Rejected("Unknown driver $id")
        if (info.isBundled) return Change.Rejected("The bundled driver cannot be deleted")
        val remaining = drivers.filterNot { it.driverId == id }
        val lkg = lastKnownGoodId?.takeIf { it != id }
        val active = if (activeId == id) null else activeId
        val rollback = if (activeId == id) RollbackEvent(id, null, "Active driver deleted") else lastRollback
        return Change.Updated(copy(drivers = remaining, activeId = active, lastKnownGoodId = lkg, lastRollback = rollback))
    }

    /** User-triggered rollback to the last known-good driver (FR-DRV-5). */
    fun manualRollback(): Change {
        val target = lastKnownGoodId ?: return Change.Rejected("No known-good driver yet")
        if (target == activeId) return Change.Rejected("Already on the last known-good driver")
        if (find(target) == null) return Change.Rejected("Last known-good driver is no longer installed")
        return Change.Updated(copy(activeId = target, lastRollback = RollbackEvent(activeId ?: "none", target, "Manual rollback")))
    }

    fun withSysmemFallback(enabled: Boolean) = copy(sysmemFallback = enabled)
}
