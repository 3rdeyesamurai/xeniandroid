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
    @SerialName("upstream_provenance") val upstreamProvenance: UpstreamProvenance? = null,
) {
    /** Always true for a parsed manifest: the parser only accepts `sha256_status = "pinned"` with a 64-hex digest. */
    val hasPinnedSha: Boolean get() = sha256Status == DriverManifestParser.PINNED && Sha256.isValidHex(zipSha256)
}

/** Where the bundled driver ZIP came from (schema `upstream_provenance`; every field is required when the object is present). */
@Serializable
data class UpstreamProvenance(
    val repository: String,
    @SerialName("release_tag") val releaseTag: String,
    @SerialName("asset_name") val assetName: String,
    @SerialName("release_url") val releaseUrl: String,
    val author: String,
)

sealed interface ManifestParseResult {
    data class Success(val manifest: DriverManifest) : ManifestParseResult

    data class Failure(val reason: String) : ManifestParseResult
}

object DriverManifestParser {
    /** The only `sha256_status` the schema allows: every known-good entry carries a real digest. */
    const val PINNED = "pinned"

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

    private val idPattern = Regex("^[a-z0-9](?:[a-z0-9._-]{0,62}[a-z0-9_-])?$")
    private val commitPattern = Regex("^[0-9a-f]{40}$")
    private val sha256Pattern = Regex("^[0-9a-f]{64}$")

    /** The two entry libraries the schema (and native `turnip_loader`) accept. */
    private val entryLibraries = setOf("vulkan.ad08xx.so", "libvulkan_freedreno.so")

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
            if (d.displayName.isEmpty()) return "${d.driverId}: empty display_name"
            if (d.abi != "arm64-v8a") return "${d.driverId}: abi must be arm64-v8a"
            if (d.bundledAssetPath.isEmpty()) return "${d.driverId}: empty bundled_asset_path"
            if (d.entryLibrary !in entryLibraries) return "${d.driverId}: unexpected entry_library '${d.entryLibrary}'"
            if (!commitPattern.matches(d.mesaMinCommit)) return "${d.driverId}: bad mesa_min_commit"
            if (d.mesaMergeRequests.isEmpty() || d.mesaMergeRequests.any { it < 1 }) return "${d.driverId}: bad mesa_merge_requests"
            if (d.license.isEmpty()) return "${d.driverId}: empty license"
            if (d.sha256Status != PINNED) return "${d.driverId}: sha256_status must be '$PINNED', was '${d.sha256Status}'"
            if (!sha256Pattern.matches(d.zipSha256)) return "${d.driverId}: zip_sha256 must be 64 lowercase hex characters"
            d.upstreamProvenance?.let { p ->
                if (listOf(p.repository, p.releaseTag, p.assetName, p.releaseUrl, p.author).any { it.isEmpty() }) {
                    return "${d.driverId}: upstream_provenance fields must be non-empty"
                }
            }
        }
        return null
    }
}
