package com.xenia.fold7.library

import com.xenia.fold7.nativebridge.SafVfsBridge
import com.xenia.fold7.nativebridge.XeStatus
import com.xenia.fold7.nativebridge.isOk

/** An opened SAF file whose descriptor can be detached for native ownership. */
interface DetachableFd {
    val sizeBytes: Long

    /** Detaches the raw fd from its `ParcelFileDescriptor`; the wrapper no longer owns or closes it. */
    fun detachFd(): Int

    /** Closes a wrapper that was never detached. */
    fun close()
}

/** Opens SAF documents for reading. The Android implementation wraps `ContentResolver.openFileDescriptor(uri, "r")`. */
interface FileDescriptorSource {
    /** @return null when the document cannot be opened (revoked permission, deleted file, provider error). */
    fun open(uriKey: String): DetachableFd?

    /** Last-resort close of a raw fd that was detached but never accepted by native (e.g. the bridge threw). */
    fun closeRaw(fd: Int)
}

sealed interface HandoffResult {
    data class Registered(val uriKey: String, val sizeBytes: Long) : HandoffResult

    data class OpenFailed(val uriKey: String) : HandoffResult

    /** Non-seekable or sizeless provider: `pread` needs a known size, so the title is listed as unreadable (FR-LIB-6). */
    data class SizeUnknown(val uriKey: String) : HandoffResult

    data class NativeRejected(val uriKey: String, val status: XeStatus) : HandoffResult

    data class BridgeUnavailable(val uriKey: String) : HandoffResult
}

/**
 * SAF -> Rust `saf_vfs` handoff (FR-LIB-3): open read-only, detach the fd, pass it to `saf_register_fd`.
 *
 * Ownership rules implemented here (contracts/ffi/media-and-io.md section 2):
 * 1. The fd is opened read-only; no JVM `byte[]` copies are made.
 * 2. After [DetachableFd.detachFd] the JVM never closes the fd, **even if native returns an error** - the contract
 *    says ownership transfers with the call. (Open question for Backend: confirm Rust drops the `OwnedFd` on every
 *    error path of `saf_register_fd`.)
 * 3. The only exception is the bridge throwing before the call completes (library missing), where nothing took
 *    ownership; then the raw fd is closed via [FileDescriptorSource.closeRaw] so it cannot leak.
 */
class SafFdHandoff(
    private val source: FileDescriptorSource,
    private val bridge: SafVfsBridge,
) {
    fun handOff(uriKey: String): HandoffResult {
        val opened = source.open(uriKey) ?: return HandoffResult.OpenFailed(uriKey)
        val size = opened.sizeBytes
        if (size < 0) {
            opened.close()
            return HandoffResult.SizeUnknown(uriKey)
        }
        val fd = opened.detachFd()
        val status = try {
            bridge.registerFd(uriKey, fd, size)
        } catch (e: UnsatisfiedLinkError) {
            source.closeRaw(fd)
            return HandoffResult.BridgeUnavailable(uriKey)
        }
        return if (status.isOk) HandoffResult.Registered(uriKey, size) else HandoffResult.NativeRejected(uriKey, status)
    }

    fun release(uriKey: String): XeStatus = bridge.unregisterFd(uriKey)
}
