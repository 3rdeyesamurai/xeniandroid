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
    private val contractExample = File("../docs/architecture/contracts/examples/bundled-turnip-a8xx.manifest.json")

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
    fun bundledAssetMatchesContractExampleExceptForThePinnedArtifact() {
        val asset = (DriverManifestParser.parse(bundledAsset.readText()) as ManifestParseResult.Success).manifest
        val example = (DriverManifestParser.parse(contractExample.readText()) as ManifestParseResult.Success).manifest
        assertEquals("zip security limits are contract-owned", example.zipSecurityLimits, asset.zipSecurityLimits)
        val a = asset.knownGoodDrivers.single()
        val e = example.knownGoodDrivers.single()
        assertEquals(e.abi, a.abi)
        assertEquals(e.entryLibrary, a.entryLibrary)
        assertEquals(e.mesaMinCommit, a.mesaMinCommit)
        assertEquals(e.mesaMergeRequests, a.mesaMergeRequests)
        assertEquals(e.bundledAssetPath, a.bundledAssetPath)
        assertEquals(e.license, a.license)
        assertFalse("the contract example still has no pin", e.hasPinnedSha)
    }

    private fun pinned(sha: String) = DriverTestAssets.pinnedTo(sha)

    @Test
    fun pendingVariantOfTheAssetIsStillAValidUnpinnedManifest() {
        val m = (DriverManifestParser.parse(DriverTestAssets.pendingManifest) as ManifestParseResult.Success).manifest
        assertFalse(m.knownGoodDrivers.single().hasPinnedSha)
        assertNull(m.findBySha("27e400a39cae06ac22695d74b837449868f712c679662c5793776bd575eca3bd"))
    }

    @Test
    fun pinnedEntryMatchesByShaCaseInsensitively() {
        val sha = "ab".repeat(32)
        val m = (DriverManifestParser.parse(pinned(sha)) as ManifestParseResult.Success).manifest
        assertNotNull(m.findBySha(sha.uppercase()))
        assertTrue(m.knownGoodDrivers.single().hasPinnedSha)
    }

    @Test
    fun rejectsPinnedStatusWithoutRealDigest() {
        val bad = bundledAsset.readText().replace("27e400a39cae06ac22695d74b837449868f712c679662c5793776bd575eca3bd", "PENDING_M0_ARTIFACT_PIN")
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
