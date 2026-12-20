package com.xenia.fold7.drivers

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.Json

/** Kotlin model of docs/architecture/contracts/driver-manifest.schema.json (schema_version 1.0.0). */
@Serializable
data class DriverManifest(
    @SerialName("schema_version") val schemaVersion: String,
    @SerialName("zip_security_limits") val zipSecurityLimits: ZipSecurityLimits,
    @SerialName("known_good_drivers") val knownGoodDrivers: List<KnownGoodDriver>,
) {
    fun findBySha(sha256Hex: String): KnownGoodDriver? =
        knownGoodDrivers.firstOrNull { it.hasPinnedSha && it.zipSha256.equals(sha256Hex, ignoreCase = true) }

    fun findById(driverId: String): KnownGoodDriver? = knownGoodDrivers.firstOrNull { it.driverId == driverId }
}

@Serializable
data class ZipSecurityLimits(
    @SerialName("max_uncompressed_bytes") val maxUncompressedBytes: Long,
    @SerialName("max_entry_count") val maxEntryCount: Int,
    @SerialName("forbid_symlinks") val forbidSymlinks: Boolean,
    @SerialName("forbid_path_traversal") val forbidPathTraversal: Boolean,
    @SerialName("required_elf_machine") val requiredElfMachine: String,
)

@Serializable
data class KnownGoodDriver(
    @SerialName("driver_id") val driverId: String,
    @SerialName("display_name") val displayName: String,
    val abi: String,
    @SerialName("bundled_asset_path") val bundledAssetPath: String,
    @SerialName("entry_library") val entryLibrary: String,
    @SerialName("mesa_min_commit") val mesaMinCommit: String,
    @SerialName("mesa_merge_requests") val mesaMergeRequests: List<Int>,
    @SerialName("zip_sha256") val zipSha256: String,
    @SerialName("sha256_status") val sha256Status: String,
    val license: String,
    @SerialName("default_tu_debug_sysmem") val defaultTuDebugSysmem: Boolean,
) {
    /** False while the artifact pin is still `PENDING_M0_ARTIFACT_PIN` (toolchain-matrix.md). */
    val hasPinnedSha: Boolean get() = sha256Status == "pinned" && Sha256.isValidHex(zipSha256)
}

sealed interface ManifestParseResult {
    data class Success(val manifest: DriverManifest) : ManifestParseResult

    data class Failure(val reason: String) : ManifestParseResult
}

object DriverManifestParser {
    private val json = Json { ignoreUnknownKeys = false }

    /** Strict (unknown keys rejected, like the schema's additionalProperties=false) plus semantic checks. */
    fun parse(text: String): ManifestParseResult {
        val manifest = try {
            json.decodeFromString(DriverManifest.serializer(), text)
        } catch (e: SerializationException) {
            return ManifestParseResult.Failure("invalid manifest: ${e.message?.lineSequence()?.firstOrNull()}")
        } catch (e: IllegalArgumentException) {
            return ManifestParseResult.Failure("invalid manifest: ${e.message?.lineSequence()?.firstOrNull()}")
        }
        val problem = validate(manifest)
        return if (problem == null) ManifestParseResult.Success(manifest) else ManifestParseResult.Failure(problem)
    }

    private val idPattern = Regex("^[a-z0-9._-]+$")
    private val commitPattern = Regex("^[0-9a-f]{40}$")

    private fun validate(m: DriverManifest): String? {
        if (m.schemaVersion != "1.0.0") return "unsupported schema_version ${m.schemaVersion}"
        val limits = m.zipSecurityLimits
        if (limits.maxUncompressedBytes !in 1_048_576..67_108_864) return "max_uncompressed_bytes out of range"
        if (limits.maxEntryCount !in 1..32) return "max_entry_count out of range"
        if (!limits.forbidSymlinks || !limits.forbidPathTraversal) return "zip security limits must forbid symlinks and path traversal"
        if (limits.requiredElfMachine != "EM_AARCH64") return "required_elf_machine must be EM_AARCH64"
        if (m.knownGoodDrivers.isEmpty()) return "known_good_drivers is empty"
        for (d in m.knownGoodDrivers) {
            if (!idPattern.matches(d.driverId)) return "bad driver_id '${d.driverId}'"
            if (d.abi != "arm64-v8a") return "${d.driverId}: abi must be arm64-v8a"
            if (d.entryLibrary != "libvulkan_freedreno.so") return "${d.driverId}: unexpected entry_library"
            if (!commitPattern.matches(d.mesaMinCommit)) return "${d.driverId}: bad mesa_min_commit"
            when (d.sha256Status) {
                "pinned" -> if (!Sha256.isValidHex(d.zipSha256)) return "${d.driverId}: pinned entry needs a 64-hex zip_sha256"
                "pending_m0_artifact_pin" -> if (d.zipSha256 != PENDING_PIN) return "${d.driverId}: pending entry must use $PENDING_PIN"
                else -> return "${d.driverId}: unknown sha256_status '${d.sha256Status}'"
            }
        }
        return null
    }

    const val PENDING_PIN = "PENDING_M0_ARTIFACT_PIN"
}
