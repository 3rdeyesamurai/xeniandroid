package com.xenia.fold7.policy

import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Static policy gates run in the JVM (NFR-14, FR-LIB-5, GATE-C9, FR-FOLD-2). The merged-manifest equivalent runs in
 * Gradle as `checkDebugManifestPermissions`; this test covers the source manifest so a regression fails `testDebugUnitTest`.
 */
class ManifestAndSourcePolicyTest {
    private val manifestFile = File("src/main/AndroidManifest.xml")
    private val kotlinMain = File("src/main/kotlin")

    private fun declaredPermissions(): List<String> {
        val doc = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }.newDocumentBuilder().parse(manifestFile)
        val ns = "http://schemas.android.com/apk/res/android"
        return listOf("uses-permission", "uses-permission-sdk-23", "uses-permission-sdk-m").flatMap { tag ->
            val nodes = doc.getElementsByTagName(tag)
            (0 until nodes.length).map { (nodes.item(it) as org.w3c.dom.Element).getAttributeNS(ns, "name") }
        }
    }

    @Test
    fun manifestExists() = assertTrue(manifestFile.absolutePath, manifestFile.isFile)

    @Test
    fun noInternetPermission() = assertFalse(declaredPermissions().contains("android.permission.INTERNET"))

    @Test
    fun noManageExternalStorage() = assertFalse(declaredPermissions().contains("android.permission.MANAGE_EXTERNAL_STORAGE"))

    @Test
    fun noLegacyBroadStoragePermissions() {
        val broad = setOf("android.permission.READ_EXTERNAL_STORAGE", "android.permission.WRITE_EXTERNAL_STORAGE")
        assertEquals(emptyList<String>(), declaredPermissions().filter { it in broad })
    }

    @Test
    fun manifestTextHasNoBannedPermissionStrings() {
        val text = manifestFile.readText().replace(Regex("<!--.*?-->", RegexOption.DOT_MATCHES_ALL), "") // comments may name the rule
        assertFalse(text.contains("INTERNET"))
        assertFalse(text.contains("MANAGE_EXTERNAL_STORAGE"))
    }

    /** FR-FOLD-3 / EC-6: folding must not recreate the Activity, so the fold-related config changes are handled in place. */
    @Test
    fun activityHandlesFoldConfigChangesWithoutRecreation() {
        val doc = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }.newDocumentBuilder().parse(manifestFile)
        val ns = "http://schemas.android.com/apk/res/android"
        val activities = doc.getElementsByTagName("activity")
        val main = (0 until activities.length).map { activities.item(it) as org.w3c.dom.Element }
            .single { it.getAttributeNS(ns, "name") == ".MainActivity" }
        val handled = main.getAttributeNS(ns, "configChanges").split('|').toSet()
        val required = setOf("screenSize", "smallestScreenSize", "screenLayout", "orientation", "keyboardHidden")
        assertEquals("missing configChanges", emptySet<String>(), required - handled)
    }

    @Test
    fun noAudioTrackInKotlinSources() {
        val offenders = kotlinMain.walkTopDown().filter { it.extension == "kt" && it.readText().contains("AudioTrack") }.toList()
        assertEquals("Audio must go through native AAudio/Oboe (GATE-C9)", emptyList<File>(), offenders)
    }

    @Test
    fun composeLayersNeverRotateTheGameSurface() {
        val pattern = Regex("""\.rotate\(|rotationZ|rotationX|rotationY|graphicsLayer""")
        val offenders = kotlinMain.walkTopDown()
            .filter { it.extension == "kt" && "emulation" in it.path }
            .filter { pattern.containsMatchIn(it.readText()) }.toList()
        assertEquals("Pre-rotation belongs to the native presenter blit only", emptyList<File>(), offenders)
    }
}
