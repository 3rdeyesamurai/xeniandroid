plugins {
    alias(libs.plugins.android.library)
}

val releaseProfileProp = (project.findProperty("xeniaReleaseProfile") as String?) ?: "fat-fallback"
val isCrossLto = releaseProfileProp == "cross-lto"
val rustReleaseProfile = if (isCrossLto) "release-cross-lto" else "release-fat-fallback"
val rustWorkspaceDir = file("src/main/rust")
val rustTargetDir = layout.buildDirectory.dir("rust-target").get().asFile
val rustDebugLibDir = File(rustTargetDir, "aarch64-linux-android/debug")
val rustReleaseLibDir = File(rustTargetDir, "aarch64-linux-android/$rustReleaseProfile")

fun makeRustFlags(crossLto: Boolean): String {
    val cargoHome = System.getenv("CARGO_HOME") ?: (System.getProperty("user.home") + "/.cargo")
    val rustupHome = System.getenv("RUSTUP_HOME") ?: (System.getProperty("user.home") + "/.rustup")
    val base = mutableListOf(
        "-C", "target-feature=+crc,+dotprod,+fp16,+lse,-sve,-sve2",
        "-C", "link-arg=-Wl,-z,max-page-size=16384",
        "-C", "link-arg=-Wl,-z,common-page-size=16384",
        "--remap-path-prefix=${rootDir.absolutePath}=/src",
        "--remap-path-prefix=$cargoHome=/cargo",
        "--remap-path-prefix=$rustupHome=/rustup",
    )
    if (crossLto) {
        base.addAll(listOf("-C", "linker-plugin-lto", "-C", "embed-bitcode=yes"))
    }
    return base.joinToString(" ")
}

val cargoNdkBuildDebug = tasks.register<Exec>("cargoNdkBuildDebug") {
    workingDir = rustWorkspaceDir
    environment("CARGO_TARGET_DIR", rustTargetDir.absolutePath)
    environment("CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS", makeRustFlags(false))
    commandLine(
        "cargo", "ndk",
        "-t", "arm64-v8a",
        "-P", "35",
        "build",
        "--locked",
        "-p", "xenia-android-runtime",
    )
}

val cargoNdkBuildRelease = tasks.register<Exec>("cargoNdkBuildRelease") {
    workingDir = rustWorkspaceDir
    environment("CARGO_TARGET_DIR", rustTargetDir.absolutePath)
    environment("CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS", makeRustFlags(isCrossLto))
    commandLine(
        "cargo", "ndk",
        "-t", "arm64-v8a",
        "-P", "35",
        "build",
        "--locked",
        "--profile", rustReleaseProfile,
        "-p", "xenia-android-runtime",
    )
}

android {
    namespace = "com.xenia.fold7.core"
    compileSdk = libs.versions.compileSdk.get().toInt()
    ndkVersion = libs.versions.ndk.get()

    defaultConfig {
        minSdk = libs.versions.minSdk.get().toInt()
        ndk {
            abiFilters += "arm64-v8a"
        }
        externalNativeBuild {
            cmake {
                arguments += listOf(
                    "-DANDROID_STL=c++_shared",
                    "-DANDROID_PLATFORM=android-35",
                    "-DANDROID_SUPPORT_FLEXIBLE_PAGE_SIZES=ON",
                    "-DCMAKE_POLICY_VERSION_MINIMUM=3.5",
                )
            }
        }
    }

    buildTypes {
        debug {
            externalNativeBuild {
                cmake {
                    arguments += listOf(
                        "-DXENIA_RUST_LIB_DIR=${rustDebugLibDir.absolutePath}",
                        "-DXENIA_CROSS_LTO=OFF",
                    )
                }
            }
        }
        release {
            isMinifyEnabled = false
            externalNativeBuild {
                cmake {
                    arguments += listOf(
                        "-DXENIA_RUST_LIB_DIR=${rustReleaseLibDir.absolutePath}",
                        "-DXENIA_CROSS_LTO=${if (isCrossLto) "ON" else "OFF"}",
                    )
                }
            }
        }
    }

    externalNativeBuild {
        cmake {
            path = file("src/main/cpp/CMakeLists.txt")
            version = libs.versions.cmake.get()
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_21
        targetCompatibility = JavaVersion.VERSION_21
    }
}

tasks.configureEach {
    if (name.startsWith("buildCMakeDebug") || name.startsWith("configureCMakeDebug")) {
        dependsOn(cargoNdkBuildDebug)
    }
    if (name.startsWith("buildCMakeRelWithDebInfo") || name.startsWith("configureCMakeRelWithDebInfo") ||
        name.startsWith("buildCMakeRelease") || name.startsWith("configureCMakeRelease")) {
        dependsOn(cargoNdkBuildRelease)
    }
}
