package com.xenia.fold7.emulation

import com.xenia.fold7.nativebridge.RuntimeBridge
import com.xenia.fold7.nativebridge.XeStatus
import java.io.File
import java.io.IOException

/** The bundled profile files under `assets/profiles`. */
interface ProfileSource {
    /** File names in `profiles/games`, e.g. `4D5307D5.toml`. */
    fun gamePresetNames(): List<String>

    fun readGamePreset(name: String): String

    /** `profiles/xenia-canary.config.toml`. */
    fun readBaseProfile(): String
}

sealed interface LaunchOutcome {
    /** Only produced when native returned OK. */
    data object Launched : LaunchOutcome

    data object CoreNotLinked : LaunchOutcome

    data class Failed(val status: XeStatus, val detail: String) : LaunchOutcome
}

/**
 * Starts a title: writes the bundled per-title presets to `<presetDir>/<ID>.config.toml` unless that file exists (so edits
 * made by the user or saved by the emulator survive), then calls `launchTitle(uriKey, baseProfileToml)`.
 */
class TitleLauncher(
    private val runtime: RuntimeBridge,
    private val profiles: ProfileSource,
    /** `<filesDir>/xenia/config`. */
    private val presetDir: File,
) {
    /** True when the host accepts a new launch: it is idle or failed. Anything else means a title still holds the host. */
    fun canStart(): Boolean {
        val state = try {
            CoreStatus.decode(runtime.coreStatus()).state
        } catch (e: LinkageError) {
            CoreState.Unknown
        }
        return state == CoreState.Idle || state == CoreState.Failed
    }

    fun launch(uriKey: String): LaunchOutcome {
        val base = try {
            installPresets()
            profiles.readBaseProfile()
        } catch (e: IOException) {
            return LaunchOutcome.Failed(XeStatus.IO_ERROR, e.message.orEmpty())
        }
        val status = try {
            runtime.launchTitle(uriKey, base)
        } catch (e: LinkageError) {
            XeStatus.UNSUPPORTED_PLATFORM_API
        }
        return mapLaunch(status) { runtime.lastError() }
    }

    private fun installPresets() {
        val names = profiles.gamePresetNames().mapNotNull { name -> presetFileName(name)?.let { name to it } }
        if (names.isEmpty()) return
        if (!presetDir.isDirectory && !presetDir.mkdirs()) throw IOException("cannot create ${presetDir.path}")
        for ((asset, target) in names) {
            val file = File(presetDir, target)
            if (!file.exists()) file.writeText(profiles.readGamePreset(asset))
        }
    }

    companion object {
        private val TITLE_ID = Regex("[0-9A-F]{8}")

        /** `4D5307D5.toml` becomes `4D5307D5.config.toml`; anything whose stem is not 8 uppercase hex digits is not a preset. */
        fun presetFileName(assetName: String): String? {
            if (!assetName.endsWith(".toml")) return null
            val id = assetName.removeSuffix(".toml")
            return if (TITLE_ID.matches(id)) "$id.config.toml" else null
        }

        /** [lastError] is read only for a failure that is not CORE_NOT_LINKED. */
        fun mapLaunch(status: XeStatus, lastError: () -> String): LaunchOutcome = when (status) {
            XeStatus.OK -> LaunchOutcome.Launched
            XeStatus.CORE_NOT_LINKED -> LaunchOutcome.CoreNotLinked
            else -> LaunchOutcome.Failed(status, lastError())
        }

        fun describe(title: String, outcome: LaunchOutcome): String = when (outcome) {
            LaunchOutcome.Launched -> "Launched $title"
            LaunchOutcome.CoreNotLinked -> "This build does not contain the emulator core, so $title cannot start"
            is LaunchOutcome.Failed ->
                "Could not launch $title (${outcome.status.name})" + outcome.detail.takeIf { it.isNotBlank() }?.let { ": $it" }.orEmpty()
        }
    }
}
