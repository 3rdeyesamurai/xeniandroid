package com.xenia.fold7.emulation

import com.xenia.fold7.nativebridge.RuntimeBridge
import com.xenia.fold7.nativebridge.isOk

/**
 * Pauses the title while the game is not on screen: when the activity is stopped and when the Play destination is left.
 * Each reason remembers its own pause, and the title resumes only when the last reason that paused it goes away, so a
 * title the other reason (or anyone else) paused is never resumed by mistake.
 *
 * The host accepts a pause only while the title is Running. A pause wished for during Booting is kept and applied by
 * [poll] once the status shows Running; [schedulePoll] runs the given task a short time later, off the main thread.
 */
class TitlePauser(
    private val runtime: RuntimeBridge,
    private val schedulePoll: (Runnable) -> Unit = {},
) {
    private enum class Reason { Activity, Tab }

    /** Reasons whose pause is in effect. */
    private val paused = mutableSetOf<Reason>()

    /** Reasons that asked for a pause while the title was still Booting. */
    private val wished = mutableSetOf<Reason>()

    /** A resume was requested and the host may still report Paused. */
    private var resuming = false

    @Synchronized
    fun onActivityStopped() = hide(Reason.Activity)

    @Synchronized
    fun onActivityStarted() = show(Reason.Activity)

    /** The Play destination left composition: the surface is gone, so the title must not keep running. */
    @Synchronized
    fun onPlayHidden() = hide(Reason.Tab)

    @Synchronized
    fun onPlayShown() = show(Reason.Tab)

    /** Applies a pause that was wished for during Booting once the title runs; drops the wish when the title is gone. */
    @Synchronized
    fun poll() {
        if (wished.isEmpty()) return
        when (state()) {
            CoreState.Booting -> schedulePoll(Runnable { poll() })
            CoreState.Running -> {
                if (runtime.setPaused(true).isOk) paused += wished
                wished.clear()
            }
            else -> wished.clear()
        }
    }

    private fun hide(reason: Reason) {
        val state = state()
        dropStaleReasons(state)
        when (state) {
            CoreState.Running -> {
                // Running with reasons still recorded means the pause they stood for is over.
                paused.clear()
                resuming = false
                if (runtime.setPaused(true).isOk) paused += reason
            }
            CoreState.Paused -> when {
                // A resume was requested but the host still reports Paused: pause again so the title does not run unseen.
                resuming -> {
                    resuming = false
                    if (runtime.setPaused(true).isOk) paused += reason
                }
                // Someone already holds the title paused: this reason joins them so the resume waits for both.
                paused.isNotEmpty() -> paused += reason
            }
            CoreState.Booting -> {
                val first = wished.isEmpty()
                wished += reason
                if (first) schedulePoll(Runnable { poll() })
            }
            else -> Unit
        }
    }

    private fun show(reason: Reason) {
        dropStaleReasons(state())
        wished -= reason
        if (paused.remove(reason) && paused.isEmpty()) resuming = runtime.setPaused(false).isOk
    }

    /** A title that is gone takes its pause reasons with it, so the next title starts clean. */
    private fun dropStaleReasons(state: CoreState) {
        if (state == CoreState.Idle || state == CoreState.Failed || state == CoreState.Stopping) {
            paused.clear()
            wished.clear()
            resuming = false
        }
    }

    private fun state(): CoreState = try {
        CoreStatus.decode(runtime.coreStatus()).state
    } catch (e: LinkageError) {
        CoreState.Unknown
    }
}
