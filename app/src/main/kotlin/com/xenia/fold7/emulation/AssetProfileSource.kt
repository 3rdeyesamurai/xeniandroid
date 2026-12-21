package com.xenia.fold7.emulation

import android.content.res.AssetManager

class AssetProfileSource(private val assets: AssetManager) : ProfileSource {
    override fun gamePresetNames(): List<String> = assets.list(GAMES_DIR)?.toList().orEmpty()

    override fun readGamePreset(name: String): String = read("$GAMES_DIR/$name")

    override fun readBaseProfile(): String = read("$ROOT/xenia-canary.config.toml")

    private fun read(path: String): String = assets.open(path).bufferedReader().use { it.readText() }

    private companion object {
        const val ROOT = "profiles"
        const val GAMES_DIR = "$ROOT/games"
    }
}
