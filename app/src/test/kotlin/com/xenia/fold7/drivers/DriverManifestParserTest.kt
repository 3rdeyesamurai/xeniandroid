package com.xenia.fold7.drivers

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DriverManifestParserTest {
    private val bundledAsset = File("src/main/assets/drivers/bundled-turnip-a8xx.manifest.json")
    private val contractExample = File("../docs/architecture/contracts/examples/bundled-turnip-a8xx.manifest.json")

    @Test
    fun parsesBundledAssetWithPendingPin() {
        val result = DriverManifestParser.parse(bundledAsset.readText())
        assertTrue(result.toString(), result is ManifestParseResult.Success)
        val m = (result as ManifestParseResult.Success).manifest
        val d = m.knownGoodDrivers.single()
        assertEquals("turnip-a8xx-bundled-v1", d.driverId)
        assertEquals(listOf(39874, 44838, 46551), d.mesaMergeRequests)
        assertFalse("pin is still pending", d.hasPinnedSha)
        assertNull("a pending pin never matches a real digest", m.findBySha("0".repeat(64)))
        assertEquals(67_108_864L, m.zipSecurityLimits.maxUncompressedBytes)
    }

    @Test
    fun bundledAssetStaysIdenticalToContractExample() {
        assertEquals(contractExample.readText(), bundledAsset.readText())
    }

    private fun pinned(sha: String) = bundledAsset.readText()
        .replace("PENDING_M0_ARTIFACT_PIN", sha).replace("pending_m0_artifact_pin", "pinned")

    @Test
    fun pinnedEntryMatchesByShaCaseInsensitively() {
        val sha = "ab".repeat(32)
        val m = (DriverManifestParser.parse(pinned(sha)) as ManifestParseResult.Success).manifest
        assertNotNull(m.findBySha(sha.uppercase()))
        assertTrue(m.knownGoodDrivers.single().hasPinnedSha)
    }

    @Test
    fun rejectsPinnedStatusWithoutRealDigest() {
        val bad = bundledAsset.readText().replace("pending_m0_artifact_pin", "pinned")
        assertTrue(DriverManifestParser.parse(bad) is ManifestParseResult.Failure)
    }

    @Test
    fun rejectsUnknownKeysAndBadSecurityLimits() {
        val text = bundledAsset.readText()
        assertTrue(DriverManifestParser.parse(text.replace("\"schema_version\": \"1.0.0\",", "\"schema_version\": \"1.0.0\", \"extra\": 1,")) is ManifestParseResult.Failure)
        assertTrue(DriverManifestParser.parse(text.replace("\"forbid_symlinks\": true", "\"forbid_symlinks\": false")) is ManifestParseResult.Failure)
        assertTrue(DriverManifestParser.parse(text.replace("67108864", "999999999")) is ManifestParseResult.Failure)
        assertTrue(DriverManifestParser.parse(text.replace("EM_AARCH64", "EM_X86_64")) is ManifestParseResult.Failure)
        assertTrue(DriverManifestParser.parse(text.replace("\"1.0.0\"", "\"2.0.0\"")) is ManifestParseResult.Failure)
    }

    @Test
    fun rejectsMalformedJson() {
        assertTrue(DriverManifestParser.parse("{not json") is ManifestParseResult.Failure)
        assertTrue(DriverManifestParser.parse("{}") is ManifestParseResult.Failure)
    }
}
