import com.android.build.api.artifact.SingleArtifact
import javax.xml.parsers.DocumentBuilderFactory

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.kotlin.serialization)
}

android {
    namespace = "com.xenia.fold7"
    compileSdk = libs.versions.compileSdk.get().toInt()
    ndkVersion = libs.versions.ndk.get()
    buildToolsVersion = "36.0.0"

    defaultConfig {
        applicationId = "com.xenia.fold7"
        minSdk = libs.versions.minSdk.get().toInt()
        targetSdk = libs.versions.targetSdk.get().toInt()
        versionCode = 1
        versionName = "0.1.0-m0"

        ndk {
            abiFilters += "arm64-v8a"
        }
    }

    buildTypes {
        debug {
            isMinifyEnabled = false
        }
        release {
            isMinifyEnabled = false
            // Unsigned by default: the release key never enters the repo (ADR-0010).
            // -PxeniaSideloadSigning=true signs with this machine's Android debug key, so the
            // optimized build can be sideloaded for testing. Never distribute that APK.
            signingConfig =
                if ((project.findProperty("xeniaSideloadSigning") as String?) == "true") {
                    signingConfigs.getByName("debug")
                } else {
                    null
                }
        }
    }

    packaging {
        jniLibs {
            // Required per repo-layout.md and ci-local.sh (--legacy-packaging)
            useLegacyPackaging = true
        }
    }

    dependenciesInfo {
        includeInApk = false
        includeInBundle = false
    }

    lint {
        // Intentional, documented choices (toolchain-matrix.md): arm64-v8a only; targetSdk pinned to 36.
        disable += setOf("ChromeOsAbiSupport", "OldTargetApi")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_21
        targetCompatibility = JavaVersion.VERSION_21
    }
}

dependencies {
    implementation(project(":emulator-core"))

    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.compose.foundation)
    implementation(libs.androidx.compose.material3)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.navigation.compose)
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.window)
    implementation(libs.androidx.window.core)
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.kotlinx.serialization.json)

    testImplementation(libs.junit)
    testImplementation(libs.kotlinx.coroutines.test)
}

// NFR-14 / FR-LIB-5 gate on the MERGED manifest (what actually ships, including library contributions).
abstract class CheckManifestPermissions : DefaultTask() {
    @get:InputFile
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val mergedManifest: RegularFileProperty

    @get:OutputFile
    abstract val report: RegularFileProperty

    @TaskAction
    fun check() {
        val banned = setOf("android.permission.INTERNET", "android.permission.MANAGE_EXTERNAL_STORAGE")
        val factory = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }
        val doc = factory.newDocumentBuilder().parse(mergedManifest.get().asFile)
        val ns = "http://schemas.android.com/apk/res/android"
        val declared = listOf("uses-permission", "uses-permission-sdk-23", "uses-permission-sdk-m").flatMap { tag ->
            val nodes = doc.getElementsByTagName(tag)
            (0 until nodes.length).map { (nodes.item(it) as org.w3c.dom.Element).getAttributeNS(ns, "name") }
        }
        val violations = declared.filter { it in banned }
        report.get().asFile.apply {
            parentFile.mkdirs()
            writeText("declared permissions: ${declared.sorted()}\nviolations: $violations\n")
        }
        if (violations.isNotEmpty()) throw GradleException("Merged manifest declares forbidden permissions: $violations")
    }
}

androidComponents {
    onVariants { variant ->
        val capName = variant.name.replaceFirstChar { it.uppercase() }
        val check = tasks.register<CheckManifestPermissions>("check${capName}ManifestPermissions") {
            mergedManifest.set(variant.artifacts.get(SingleArtifact.MERGED_MANIFEST))
            report.set(layout.buildDirectory.file("reports/manifest-permissions/${variant.name}.txt"))
        }
        tasks.matching { it.name == "assemble$capName" || it.name == "check" }.configureEach { dependsOn(check) }
    }
}
