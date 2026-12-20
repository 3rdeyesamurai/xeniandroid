package com.xenia.fold7.nativebridge

/**
 * Unified panic-free FFI status codes matching docs/architecture/contracts/ffi/README.md.
 */
enum class XeStatus(val code: Int) {
    OK(0),
    INVALID_ARG(-1),
    NOT_INITIALIZED(-2),
    ALREADY_INITIALIZED(-3),
    OUT_OF_MEMORY(-4),
    IO_ERROR(-5),
    PERMISSION_DENIED(-6),
    JIT_WX_MAPPING_DENIED(-7),
    DRIVER_SHA_MISMATCH(-8),
    DRIVER_ZIP_UNSAFE(-9),
    DRIVER_ELF_INVALID(-10),
    DRIVER_LOAD_FAILED(-11),
    CACHE_CORRUPT(-12),
    CACHE_STORAGE_LOW(-13),
    RING_FULL(-14),
    RING_EMPTY(-15),
    AUDIO_STREAM_DISCONNECTED(-16),
    UNSUPPORTED_PLATFORM_API(-17),
    INTERNAL_ERROR(-99);

    companion object {
        fun fromCode(code: Int): XeStatus = entries.firstOrNull { it.code == code } ?: INTERNAL_ERROR
    }
}

/**
 * Thin JNI facade into libxenia_android_core.so (Layer 5 -> Layer 4 xenia-android-runtime).
 */
object NativeRuntime {
    init {
        System.loadLibrary("xenia_android_core")
    }

    fun helloFromRust(): String = nativeHelloFromRust()

    fun hostPageSizeBytes(): Long = nativeHostPageSize()

    fun telemetryHeaderSizeBytes(): Long = nativeTelemetryHeaderSize()

    fun telemetrySlotSizeBytes(): Long = nativeTelemetrySlotSize()

    @JvmStatic
    private external fun nativeHelloFromRust(): String

    @JvmStatic
    private external fun nativeHostPageSize(): Long

    @JvmStatic
    private external fun nativeTelemetryHeaderSize(): Long

    @JvmStatic
    private external fun nativeTelemetrySlotSize(): Long
}
