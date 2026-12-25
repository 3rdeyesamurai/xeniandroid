package com.xenia.fold7.nativebridge

/**
 * MainActivity's onPause/onStop forward here. Android kills a backgrounded process without running `atexit`, so an
 * instrumented build (`-PxeniaPgo=generate`) writes its PGO counters at these points; a normal build's native call
 * returns OK without writing. [api] is null when the native library did not load.
 */
class PgoLifecycleHook(
    private val api: NativeRuntimeApi?,
    private val profrawPath: String,
    private val warn: (String) -> Unit,
) {
    fun onPause() = flush()

    fun onStop() = flush()

    private fun flush() {
        val status = api?.flushPgoProfile(profrawPath) ?: return
        if (status != XeStatus.OK) warn("profile write to $profrawPath failed: $status")
    }
}
