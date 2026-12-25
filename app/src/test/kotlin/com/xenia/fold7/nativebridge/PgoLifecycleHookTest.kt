package com.xenia.fold7.nativebridge

import com.xenia.fold7.nativebridge.fake.RecordingNativeRuntimeApi
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PgoLifecycleHookTest {
    private val path = "/data/user/0/com.xenia.fold7/files/xenia-pgo-%p.profraw"

    @Test
    fun onPauseAndOnStopEachFlushTheProfileToThePrivatePath() {
        val api = RecordingNativeRuntimeApi()
        val warnings = mutableListOf<String>()
        val hook = PgoLifecycleHook(api, path) { warnings += it }

        hook.onPause()
        hook.onStop()

        assertEquals(listOf("flushPgoProfile($path)", "flushPgoProfile($path)"), api.calls)
        assertTrue(warnings.isEmpty())
    }

    @Test
    fun aFailedWriteIsReported() {
        val api = RecordingNativeRuntimeApi().apply { statusFor["flushPgoProfile"] = XeStatus.IO_ERROR }
        val warnings = mutableListOf<String>()

        PgoLifecycleHook(api, path) { warnings += it }.onStop()

        assertEquals(listOf("profile write to $path failed: IO_ERROR"), warnings)
    }

    @Test
    fun withoutTheNativeLibraryNothingIsCalled() {
        val warnings = mutableListOf<String>()
        val hook = PgoLifecycleHook(null, path) { warnings += it }

        hook.onPause()
        hook.onStop()

        assertTrue(warnings.isEmpty())
    }
}
