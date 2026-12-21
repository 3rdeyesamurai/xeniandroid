package com.xenia.fold7.emulation

import com.xenia.fold7.nativebridge.RuntimeBridge
import com.xenia.fold7.nativebridge.isOk

/** Pauses a booting or running title while the activity is not visible and resumes it only if this class paused it. */
class TitlePauser(private val runtime: RuntimeBridge) {
    private var pausedByUs = false

    fun onActivityStopped() {
        val state = CoreStatus.decode(runtime.coreStatus()).state
        if (state == CoreState.Running || state == CoreState.Booting) pausedByUs = runtime.setPaused(true).isOk
    }

    fun onActivityStarted() {
        if (!pausedByUs) return
        pausedByUs = false
        runtime.setPaused(false)
    }
}
