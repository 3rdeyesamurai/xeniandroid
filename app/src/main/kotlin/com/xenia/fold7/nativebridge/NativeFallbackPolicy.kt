package com.xenia.fold7.nativebridge

/** Debug builds and tests may run on the in-memory fakes; a release build must never do so silently. */
object NativeFallbackPolicy {
    fun mustBlock(nativeLoaded: Boolean, debuggable: Boolean): Boolean = !nativeLoaded && !debuggable
}
