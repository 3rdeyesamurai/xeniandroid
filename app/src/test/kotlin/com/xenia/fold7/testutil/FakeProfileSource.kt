package com.xenia.fold7.testutil

import com.xenia.fold7.emulation.ProfileSource

class FakeProfileSource(
    private val games: Map<String, String> = mapOf("4D5307D5.toml" to "[Profile]\ntitle_id = \"4D5307D5\"\n", "README.md" to "# notes"),
    private val base: String = "[GPU]\nbase = true\n",
) : ProfileSource {
    override fun gamePresetNames(): List<String> = games.keys.toList()

    override fun readGamePreset(name: String): String = games.getValue(name)

    override fun readBaseProfile(): String = base
}
