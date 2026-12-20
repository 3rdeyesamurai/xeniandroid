package com.xenia.fold7.nativebridge

/**
 * Narrow seam over [NativeRuntime] (:emulator-core, M0 Kotlin -> JNI -> Rust link). Exists so the probe is testable on the JVM,
 * where `libxenia_android_core.so` is not loadable. Only a real device/instrumented run exercises [JniNativeRuntimeApi].
 */
interface NativeRuntimeApi {
    fun hello(): String

    fun hostPageSizeBytes(): Long

    fun telemetryHeaderSizeBytes(): Long

    fun telemetrySlotSizeBytes(): Long
}

/** Delegates to the JNI facade. Touching [NativeRuntime] loads the `.so`; that is why this is only ever called inside the probe. */
object JniNativeRuntimeApi : NativeRuntimeApi {
    override fun hello(): String = NativeRuntime.helloFromRust()

    override fun hostPageSizeBytes(): Long = NativeRuntime.hostPageSizeBytes()

    override fun telemetryHeaderSizeBytes(): Long = NativeRuntime.telemetryHeaderSizeBytes()

    override fun telemetrySlotSizeBytes(): Long = NativeRuntime.telemetrySlotSizeBytes()
}

/** Result of one probe of the native runtime. Values are read from native code, never synthesized (AGENTS.md section 7). */
sealed interface NativeRuntimeDiagnostics {
    /** The library loaded and every call returned. [warnings] lists values that disagree with the contract constants. */
    data class Linked(
        val banner: String,
        val hostPageSizeBytes: Long,
        val telemetryHeaderSizeBytes: Long,
        val telemetrySlotSizeBytes: Long,
        val warnings: List<String>,
    ) : NativeRuntimeDiagnostics

    /** The library could not be loaded or a call failed (JVM unit tests, missing ABI, broken packaging). The app keeps running on fakes. */
    data class Unavailable(val reason: String) : NativeRuntimeDiagnostics
}

/**
 * Probes the Kotlin -> JNI -> Rust link once and reports it as data. Never throws: a missing `.so` must not crash the shell.
 * Contract constants: slot size 64 B and ring header 192 B (3 cache lines, telemetry_ring.md section 1), page size 4/16/64 KiB (schema enum).
 */
class NativeRuntimeProbe(private val api: () -> NativeRuntimeApi = { JniNativeRuntimeApi }) {
    fun probe(): NativeRuntimeDiagnostics = try {
        val runtime = api()
        val banner = runtime.hello()
        val page = runtime.hostPageSizeBytes()
        val header = runtime.telemetryHeaderSizeBytes()
        val slot = runtime.telemetrySlotSizeBytes()
        NativeRuntimeDiagnostics.Linked(banner, page, header, slot, warnings(page, header, slot))
    } catch (e: LinkageError) { // UnsatisfiedLinkError, NoClassDefFoundError, ExceptionInInitializerError
        NativeRuntimeDiagnostics.Unavailable("native library not loaded: ${e.javaClass.simpleName}: ${e.message}")
    } catch (e: RuntimeException) {
        NativeRuntimeDiagnostics.Unavailable("native call failed: ${e.javaClass.simpleName}: ${e.message}")
    }

    private fun warnings(page: Long, header: Long, slot: Long): List<String> = buildList {
        if (page !in ALLOWED_PAGE_SIZES) add("host page size $page B is not 4096, 16384 or 65536")
        if (slot != EXPECTED_SLOT_BYTES) add("telemetry slot is $slot B, contract says $EXPECTED_SLOT_BYTES B")
        if (header != EXPECTED_HEADER_BYTES) add("telemetry ring header is $header B, expected $EXPECTED_HEADER_BYTES B")
    }

    companion object {
        const val EXPECTED_SLOT_BYTES = 64L
        const val EXPECTED_HEADER_BYTES = 192L
        val ALLOWED_PAGE_SIZES = setOf(4096L, 16384L, 65536L)
    }
}
