package com.xenia.fold7.testutil

import com.xenia.fold7.core.InMemoryKeyValueStore
import com.xenia.fold7.core.KeyValueStore

/** Records which keys went through [putStringNow], and can make those commits fail (a full disk). */
class CommitRecordingStore(private val inner: InMemoryKeyValueStore = InMemoryKeyValueStore()) : KeyValueStore by inner {
    val commits = mutableListOf<Pair<String, String?>>()
    var failCommits = false

    override fun putStringNow(key: String, value: String?): Boolean {
        if (failCommits) return false
        commits += key to value
        inner.putString(key, value)
        return true
    }
}
