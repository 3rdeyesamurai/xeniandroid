package com.xenia.fold7.nativebridge

import com.xenia.fold7.testutil.MainDispatcherRule
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

class NativeRuntimeProbeTest {
    @get:Rule val main = MainDispatcherRule()

    private class FakeApi(
        val page: Long = 16384,
        val header: Long = 192,
        val slot: Long = 64,
        val failWith: Throwable? = null,
    ) : com.xenia.fold7.nativebridge.fake.RecordingNativeRuntimeApi() {
        override fun hello(): String = failWith?.let { throw it } ?: "hello_from_rust:xenia-fold7-m0"

        override fun hostPageSizeBytes() = page

        override fun telemetryHeaderSizeBytes() = header

        override fun telemetrySlotSizeBytes() = slot
    }

    @Test
    fun linkedRuntimeReportsNativeValuesAndNoWarnings() {
        val d = NativeRuntimeProbe { FakeApi() }.probe() as NativeRuntimeDiagnostics.Linked
        assertEquals("hello_from_rust:xenia-fold7-m0", d.banner)
        assertEquals(16384L, d.hostPageSizeBytes)
        assertEquals(192L, d.telemetryHeaderSizeBytes)
        assertEquals(64L, d.telemetrySlotSizeBytes)
        assertTrue(d.warnings.isEmpty())
    }

    @Test
    fun contractMismatchesAreWarnedNotHidden() {
        val d = NativeRuntimeProbe { FakeApi(page = 1234, header = 64, slot = 128) }.probe() as NativeRuntimeDiagnostics.Linked
        assertEquals(3, d.warnings.size)
        assertTrue(d.warnings.any { it.contains("page size") })
        assertTrue(d.warnings.any { it.contains("slot") })
        assertTrue(d.warnings.any { it.contains("header") })
    }

    @Test
    fun allowedPageSizesAreAccepted() {
        for (p in listOf(4096L, 16384L, 65536L)) {
            assertTrue((NativeRuntimeProbe { FakeApi(page = p) }.probe() as NativeRuntimeDiagnostics.Linked).warnings.isEmpty())
        }
    }

    @Test
    fun missingLibraryBecomesUnavailableInsteadOfCrashing() {
        val d = NativeRuntimeProbe { FakeApi(failWith = UnsatisfiedLinkError("no xenia_android_core")) }.probe()
        assertTrue(d is NativeRuntimeDiagnostics.Unavailable)
        assertTrue((d as NativeRuntimeDiagnostics.Unavailable).reason.contains("UnsatisfiedLinkError"))
    }

    @Test
    fun classInitFailureAndRuntimeFailuresAreContained() {
        assertTrue(NativeRuntimeProbe { FakeApi(failWith = NoClassDefFoundError("x")) }.probe() is NativeRuntimeDiagnostics.Unavailable)
        assertTrue(NativeRuntimeProbe { FakeApi(failWith = IllegalStateException("boom")) }.probe() is NativeRuntimeDiagnostics.Unavailable)
        assertTrue(NativeRuntimeProbe { throw ExceptionInInitializerError("clinit") }.probe() is NativeRuntimeDiagnostics.Unavailable)
    }

    /** The real JNI facade under JVM unit tests: the .so is absent, so the production probe must degrade safely. */
    @Test
    fun realJniFacadeDegradesToUnavailableOnTheJvm() {
        assertTrue(NativeRuntimeProbe().probe() is NativeRuntimeDiagnostics.Unavailable)
    }

    @Test
    fun viewModelPublishesTheProbeResult() {
        val vm = NativeDiagnosticsViewModel(NativeRuntimeProbe { FakeApi() }, main.dispatcher)
        assertTrue(vm.state.value is NativeRuntimeDiagnostics.Linked)
    }

    @Test
    fun viewModelStartsEmptyUntilProbeRuns() {
        val gate = kotlinx.coroutines.test.StandardTestDispatcher()
        val vm = NativeDiagnosticsViewModel(NativeRuntimeProbe { FakeApi() }, gate)
        assertNull(vm.state.value)
        gate.scheduler.advanceUntilIdle()
        assertTrue(vm.state.value is NativeRuntimeDiagnostics.Linked)
    }
}
