package com.xenia.fold7.emulation

enum class CoreState(val label: String) {
    Idle("Idle"),
    Booting("Booting"),
    Running("Running"),
    Paused("Paused"),
    Stopping("Stopping"),
    Failed("Failed"),
    Unknown("Unknown"),
}

/** One line for the emulation screen: booting, running, paused or failed with the native error. */
fun CoreStatus.describe(error: String): String = when {
    state == CoreState.Failed -> if (error.isBlank()) "Failed" else "Failed: $error"
    !linked && state == CoreState.Idle -> "This build does not contain the emulator core"
    else -> state.label
}

/** Decoded `xe_rt_core_status`: bit 0x100 = core linked, low byte = host state. */
data class CoreStatus(val linked: Boolean, val state: CoreState) {
    companion object {
        const val LINKED_BIT = 0x100
        val UNKNOWN = CoreStatus(linked = false, state = CoreState.Unknown)

        fun decode(raw: Int): CoreStatus {
            val state = when (raw and 0xFF) {
                0 -> CoreState.Idle
                1 -> CoreState.Booting
                2 -> CoreState.Running
                3 -> CoreState.Paused
                4 -> CoreState.Stopping
                5 -> CoreState.Failed
                else -> CoreState.Unknown
            }
            return CoreStatus((raw and LINKED_BIT) != 0, state)
        }
    }
}
