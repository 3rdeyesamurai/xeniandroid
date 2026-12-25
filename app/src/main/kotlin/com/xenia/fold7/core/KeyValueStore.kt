package com.xenia.fold7.core

import android.annotation.SuppressLint
import android.content.Context
import androidx.core.content.edit

/** Minimal persistence seam (settings toggles, driver pointers, controller mapping). No network, no cloud backup. */
interface KeyValueStore {
    fun getString(key: String): String?
    fun putString(key: String, value: String?)

    /**
     * Like [putString], but on disk before it returns: for values that must survive a native crash or a process kill right
     * after. Blocks on disk I/O, so never call it on the main thread. Returns false when the write did not reach disk.
     */
    fun putStringNow(key: String, value: String?): Boolean {
        putString(key, value)
        return true
    }
    fun getBoolean(key: String, default: Boolean): Boolean
    fun putBoolean(key: String, value: Boolean)
}

class InMemoryKeyValueStore : KeyValueStore {
    private val map = HashMap<String, Any?>()

    override fun getString(key: String): String? = map[key] as? String

    override fun putString(key: String, value: String?) {
        if (value == null) map.remove(key) else map[key] = value
    }

    override fun getBoolean(key: String, default: Boolean): Boolean = map[key] as? Boolean ?: default

    override fun putBoolean(key: String, value: Boolean) {
        map[key] = value
    }
}

class SharedPreferencesKeyValueStore(context: Context, name: String = "xenia_shell") : KeyValueStore {
    private val prefs = context.applicationContext.getSharedPreferences(name, Context.MODE_PRIVATE)

    override fun getString(key: String): String? = prefs.getString(key, null)

    override fun putString(key: String, value: String?) = prefs.edit { if (value == null) remove(key) else putString(key, value) }

    // The KTX edit(commit = true) drops commit()'s result, which callers need.
    @SuppressLint("UseKtx")
    override fun putStringNow(key: String, value: String?): Boolean =
        prefs.edit().apply { if (value == null) remove(key) else putString(key, value) }.commit()

    override fun getBoolean(key: String, default: Boolean): Boolean = prefs.getBoolean(key, default)

    override fun putBoolean(key: String, value: Boolean) = prefs.edit { putBoolean(key, value) }
}
