package com.xenia.fold7.drivers

import com.xenia.fold7.nativebridge.DriverInfo
import com.xenia.fold7.nativebridge.DriverVerifyStatus
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DriverRegistryTest {
    private fun info(id: String, status: DriverVerifyStatus = DriverVerifyStatus.Unverified, bundled: Boolean = false) =
        DriverInfo(id, "Driver $id", "", "", status, bundled)

    private fun DriverRegistry.Change.updated(): DriverRegistry = (this as DriverRegistry.Change.Updated).registry

    private val base = DriverRegistry(drivers = listOf(info("bundled", DriverVerifyStatus.Verified, true), info("a"), info("b")))

    @Test
    fun mismatchCanNeverBeAddedOrSelected() {
        assertTrue(base.add(info("bad", DriverVerifyStatus.Mismatch)) is DriverRegistry.Change.Rejected)
        val withBad = base.copy(drivers = base.drivers + info("bad", DriverVerifyStatus.Mismatch))
        assertTrue(withBad.select("bad") is DriverRegistry.Change.Rejected)
        assertTrue(withBad.onInitSuccess("bad") is DriverRegistry.Change.Rejected)
    }

    @Test
    fun duplicateIdsAreRejected() = assertTrue(base.add(info("a")) is DriverRegistry.Change.Rejected)

    @Test
    fun initSuccessMakesDriverTheRollbackTarget() {
        val r = base.select("a").updated().onInitSuccess("a").updated()
        assertEquals("a", r.activeId)
        assertEquals("a", r.lastKnownGoodId)
    }

    @Test
    fun initFailureFallsBackToTheDeviceDriverAndKeepsKnownGoodForManualRollback() {
        val good = base.onInitSuccess("a").updated().select("b").updated()
        val failed = good.onInitFailure("b", "DriverLoadFailed")
        assertNull(failed.activeId)
        assertEquals(RollbackEvent("b", null, "DriverLoadFailed"), failed.lastRollback)
        assertEquals("b \u2192 device driver (DriverLoadFailed)", failed.lastRollback?.summary)
        assertEquals("a", failed.lastKnownGoodId)
        assertEquals("a", failed.manualRollback().updated().activeId)
    }

    @Test
    fun initFailureWithNoKnownGoodLeavesNoActiveDriver() {
        val failed = base.select("a").updated().onInitFailure("a", "DriverElfInvalid")
        assertNull(failed.activeId)
        assertNull(failed.lastRollback?.toDriverId)
    }

    @Test
    fun failureOfNonActiveDriverDoesNotChangeActive() {
        val r = base.onInitSuccess("a").updated().onInitFailure("b", "x")
        assertEquals("a", r.activeId)
    }

    @Test
    fun manualRollbackNeedsADistinctKnownGood() {
        assertTrue(base.manualRollback() is DriverRegistry.Change.Rejected)
        val onA = base.onInitSuccess("a").updated()
        assertTrue(onA.manualRollback() is DriverRegistry.Change.Rejected)
        val onB = onA.select("b").updated()
        assertEquals("a", onB.manualRollback().updated().activeId)
    }

    @Test
    fun bundledDriverCannotBeDeleted() = assertTrue(base.delete("bundled") is DriverRegistry.Change.Rejected)

    @Test
    fun deletingActiveDriverFallsBackToTheDeviceDriverNotKnownGood() {
        val r = base.onInitSuccess("a").updated().select("b").updated().delete("b").updated()
        assertNull(r.activeId)
        assertEquals("a", r.lastKnownGoodId)
        assertEquals(RollbackEvent("b", null, "Active driver deleted"), r.lastRollback)
        assertEquals("b \u2192 device driver (Active driver deleted)", r.lastRollback?.summary)
        assertEquals(listOf("bundled", "a"), r.drivers.map { it.driverId })
    }

    @Test
    fun deletingKnownGoodClearsPointer() {
        val r = base.onInitSuccess("a").updated().select("b").updated().delete("a").updated()
        assertNull(r.lastKnownGoodId)
        assertEquals("b", r.activeId)
    }

    @Test
    fun withDriversDropsDanglingPointers() {
        val r = base.onInitSuccess("a").updated().withDrivers(listOf(info("b")))
        assertNull(r.activeId)
        assertNull(r.lastKnownGoodId)
    }
}
