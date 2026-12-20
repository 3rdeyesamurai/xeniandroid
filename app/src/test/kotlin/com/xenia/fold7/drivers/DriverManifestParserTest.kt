package com.xenia.fold7.drivers

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DriverManifestParserTest {
    private val bundledAsset = File("src/main/assets/drivers/driver-manifest.json")

    @Test
    fun parsesBundledAssetWithThePinnedRc08Digest() {
        val result = DriverManifestParser.parse(bundledAsset.readText())
        assertTrue(result.toString(), result is ManifestParseResult.Success)
        val m = (result as ManifestParseResult.Success).manifest
        val d = m.knownGoodDrivers.single()
        assertEquals("turnip-a8xx-v26.0.0-rc08", d.driverId)
        assertEquals(listOf(39874, 44838, 46551), d.mesaMergeRequests)
        assertTrue("the artifact is pinned", d.hasPinnedSha)
        assertEquals("27e400a39cae06ac22695d74b837449868f712c679662c5793776bd575eca3bd", d.zipSha256)
        assertEquals("drivers/turnip-a8xx-pinned.zip", d.bundledAssetPath)
        assertNotNull(m.findBySha("27e400a39cae06ac22695d74b837449868f712c679662c5793776bd575eca3bd"))
        assertNull("an unrelated digest never matches", m.findBySha("0".repeat(64)))
        assertEquals(67_108_864L, m.zipSecurityLimits.maxUncompressedBytes)
    }

    @Test
    fun packagedZipHashesToTheManifestPin() {
        val zip = DriverTestAssets.bundledZip
        assertTrue("bundled ZIP must be packaged at ${zip.path}", zip.isFile)
        val actual = zip.inputStream().use { Sha256.hexOf(it) }
        assertEquals("the packaged bytes must be exactly what the manifest pins", "27e400a39cae06ac22695d74b837449868f712c679662c5793776bd575eca3bd", actual)
    }

    @Test
    fun bundledAssetConformsToTheSchemaConstants() {
        val m = (DriverManifestParser.parse(bundledAsset.readText()) as ManifestParseResult.Success).manifest
        assertEquals("1.0.0", m.schemaVersion)
        assertEquals(32, m.zipSecurityLimits.maxEntryCount)
        assertTrue(m.zipSecurityLimits.forbidSymlinks && m.zipSecurityLimits.forbidPathTraversal)
        assertEquals("EM_AARCH64", m.zipSecurityLimits.requiredElfMachine)
        val d = m.knownGoodDrivers.single()
        assertEquals("arm64-v8a", d.abi)
        assertEquals("vulkan.ad08xx.so", d.entryLibrary)
        assertEquals("pinned", d.sha256Status)
        assertEquals("901c006e67bd5e467071c3643a95a618215b1020", d.mesaMinCommit)
        assertEquals("drivers/turnip-a8xx-pinned.zip", d.bundledAssetPath)
    }

    @Test
    fun parsesUpstreamProvenanceOfTheBundledAsset() {
        val m = (DriverManifestParser.parse(bundledAsset.readText()) as ManifestParseResult.Success).manifest
        val p = m.knownGoodDrivers.single().upstreamProvenance!!
        assertEquals("K11MCH1/AdrenoToolsDrivers", p.repository)
        assertEquals("v26.0.0-rc08", p.releaseTag)
        assertEquals("turnip_a8xx.zip", p.assetName)
        assertEquals("https://github.com/K11MCH1/AdrenoToolsDrivers/releases/tag/v26.0.0-rc08", p.releaseUrl)
        assertEquals("KIMCHI", p.author)
    }

    @Test
    fun upstreamProvenanceIsOptional() {
        val text = bundledAsset.readText()
        val noProvenance = text.substring(0, text.indexOf(",\n      \"upstream_provenance\"")) + "\n    }\n  ]\n}\n"
        val result = DriverManifestParser.parse(noProvenance)
        assertTrue(result.toString(), result is ManifestParseResult.Success)
        assertNull((result as ManifestParseResult.Success).manifest.knownGoodDrivers.single().upstreamProvenance)
    }

    @Test
    fun rejectsUnknownOrEmptyUpstreamProvenanceFields() {
        val text = bundledAsset.readText()
        assertTrue(DriverManifestParser.parse(text.replace("\"author\": \"KIMCHI\"", "\"author\": \"KIMCHI\", \"extra\": 1")) is ManifestParseResult.Failure)
        assertTrue(DriverManifestParser.parse(text.replace("\"author\": \"KIMCHI\"", "\"author\": \"\"")) is ManifestParseResult.Failure)
        assertTrue(DriverManifestParser.parse(text.replace("\"author\": \"KIMCHI\"", "\"unknown\": \"KIMCHI\"")) is ManifestParseResult.Failure)
    }

    @Test
    fun acceptsBothSchemaEntryLibrariesAndNothingElse() {
        val text = bundledAsset.readText()
        assertTrue(DriverManifestParser.parse(text) is ManifestParseResult.Success)
        assertTrue(DriverManifestParser.parse(text.replace("vulkan.ad08xx.so", "libvulkan_freedreno.so")) is ManifestParseResult.Success)
        assertTrue(DriverManifestParser.parse(text.replace("vulkan.ad08xx.so", "libvulkan_other.so")) is ManifestParseResult.Failure)
        assertTrue(DriverManifestParser.parse(text.replace("vulkan.ad08xx.so", "../vulkan.ad08xx.so")) is ManifestParseResult.Failure)
    }

    private fun pinned(sha: String) = DriverTestAssets.pinnedTo(sha)

    @Test
    fun pinnedEntryMatchesByShaCaseInsensitively() {
        val sha = "ab".repeat(32)
        val m = (DriverManifestParser.parse(pinned(sha)) as ManifestParseResult.Success).manifest
        assertNotNull(m.findBySha(sha.uppercase()))
        assertTrue(m.knownGoodDrivers.single().hasPinnedSha)
    }

    @Test
    fun rejectsTheLegacyPendingPinShapeAndAnyNonStrictDigest() {
        val text = bundledAsset.readText()
        val pin = DriverTestAssets.REAL_PIN
        // Legacy pending-pin sentinel, with and without the old status: no bypass exists any more.
        val sentinel = "PENDING_M0_ARTIFACT_PIN"
        assertTrue(DriverManifestParser.parse(text.replace(pin, sentinel)) is ManifestParseResult.Failure)
        val legacy = text.replace(pin, sentinel).replace("\"sha256_status\": \"pinned\"", "\"sha256_status\": \"pending_m0_artifact_pin\"")
        assertTrue(DriverManifestParser.parse(legacy) is ManifestParseResult.Failure)
        // Status must be exactly "pinned"; digest must be 64 lowercase hex (schema pattern ^[0-9a-f]{64}$).
        assertTrue(DriverManifestParser.parse(text.replace("\"sha256_status\": \"pinned\"", "\"sha256_status\": \"unpinned\"")) is ManifestParseResult.Failure)
        assertTrue(DriverManifestParser.parse(text.replace(pin, pin.substring(1))) is ManifestParseResult.Failure)
        assertTrue(DriverManifestParser.parse(text.replace(pin, pin + "0")) is ManifestParseResult.Failure)
        assertTrue(DriverManifestParser.parse(text.replace(pin, pin.uppercase())) is ManifestParseResult.Failure)
        assertTrue(DriverManifestParser.parse(text.replace(pin, "g".repeat(64))) is ManifestParseResult.Failure)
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
