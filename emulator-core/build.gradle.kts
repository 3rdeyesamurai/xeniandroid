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

// Xenia core (ADR-0011). Set -PxeniaUpstreamDir=<patched xenia-edge tree> (or
// XENIA_UPSTREAM_DIR) to compile it and link it into libxenia_android_core.so.
// Unset, the library builds without the core and reports CORE_NOT_LINKED.
val xeniaUpstreamDir: File? =
    ((project.findProperty("xeniaUpstreamDir") as String?) ?: System.getenv("XENIA_UPSTREAM_DIR"))
        ?.takeIf { it.isNotBlank() }?.let { File(it) }
// An existing upstream build tree can be reused across variants and checkouts.
val xeniaUpstreamBuildDir: File =
    (project.findProperty("xeniaUpstreamBuildDir") as String?)?.takeIf { it.isNotBlank() }?.let { File(it) }
        ?: layout.buildDirectory.dir("xenia-upstream/arm64-v8a").get().asFile
// SDK CMake to use; a host without the pinned package can pass the documented fallback.
val xeniaCmakeVersion = (project.findProperty("xeniaCmakeVersion") as String?) ?: libs.versions.cmake.get()
val isWindowsHost = System.getProperty("os.name").startsWith("Windows")
// Emulator test builds only: the Android emulator's arm64 translator implements baseline
// ARMv8.0, so -PxeniaBaselineCpu=true drops the Fold 7 CPU extensions from the Rust and the
// upstream build. Give such a build its own -PxeniaUpstreamBuildDir.
val xeniaBaselineCpu = (project.findProperty("xeniaBaselineCpu") as String?) == "true"
// Rust PGO for the release runtime, opt-in. -PxeniaPgo=generate instruments it (feature
// pgo_instrument) for the app's separate `pgo` build type (app/build.gradle.kts), which writes
// files/xenia-pgo-<pid>.profraw on onPause/onStop. -PxeniaPgo=use -PxeniaPgoProfile=<.profdata>
// (relative to the repo root) optimizes with a profile merged by
// scripts/pgo/ingest-profdata.sh --lang rust. Unset, the build is unchanged.
val xeniaPgo = (project.findProperty("xeniaPgo") as String?)?.takeIf { it.isNotBlank() }
val xeniaPgoProfile: File? = if (xeniaPgo == "use") {
    val path = (project.findProperty("xeniaPgoProfile") as String?)?.takeIf { it.isNotBlank() }
        ?: throw GradleException("-PxeniaPgo=use needs -PxeniaPgoProfile=<merged .profdata>")
    // RUSTFLAGS is split on whitespace.
    if (path.any { it.isWhitespace() }) throw GradleException("-PxeniaPgoProfile must not contain whitespace: $path")
    rootProject.file(path).also { if (!it.isFile) throw GradleException("-PxeniaPgoProfile not found: $it") }
} else {
    if (xeniaPgo != null && xeniaPgo != "generate") throw GradleException("-PxeniaPgo must be generate or use, not $xeniaPgo")
    null
}

fun makeRustFlags(crossLto: Boolean, pgo: Boolean = false): String {
    val cargoHome = System.getenv("CARGO_HOME") ?: (System.getProperty("user.home") + "/.cargo")
    val rustupHome = System.getenv("RUSTUP_HOME") ?: (System.getProperty("user.home") + "/.rustup")
    val base = mutableListOf(
        // Cargo appends these to the workspace's .cargo/config.toml flags, so the baseline build
        // has to switch the Fold 7 extensions off by name.
        "-C", "target-feature=" + (if (xeniaBaselineCpu) "-crc,-dotprod,-fp16,-lse" else "+crc,+dotprod,+fp16,+lse") + ",-sve,-sve2",
        "-C", "link-arg=-Wl,-z,max-page-size=16384",
        "-C", "link-arg=-Wl,-z,common-page-size=16384",
        "--remap-path-prefix=${rootDir.absolutePath}=/src",
        "--remap-path-prefix=$cargoHome=/cargo",
        "--remap-path-prefix=$rustupHome=/rustup",
    )
    if (crossLto) {
        base.addAll(listOf("-C", "linker-plugin-lto", "-C", "embed-bitcode=yes"))
    }
    if (pgo && xeniaPgo == "generate") {
        // Only the default file name; xe_rt_flush_pgo_profile sets the real path at run time.
        base.addAll(listOf("-C", "profile-generate=/data/user/0/com.xenia.fold7.pgo/files"))
    }
    if (pgo && xeniaPgoProfile != null) {
        base.addAll(listOf("-C", "profile-use=${xeniaPgoProfile.absolutePath}"))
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
    environment("CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS", makeRustFlags(isCrossLto, pgo = true))
    commandLine(
        "cargo", "ndk",
        "-t", "arm64-v8a",
        "-P", "35",
        "build",
        "--locked",
        "--profile", rustReleaseProfile,
        "-p", "xenia-android-runtime",
        *(if (xeniaPgo == "generate") arrayOf("--features", "pgo_instrument") else emptyArray()),
    )
    if (xeniaPgo == "generate") {
        // -Cprofile-generate links profiler_builtins from the target's rust-std. Without it the
        // runtime's __llvm_profile_* references stay undefined until the .so link, so stop here.
        doFirst {
            val sysroot = providers.exec {
                workingDir = rustWorkspaceDir
                commandLine("rustc", "--print", "sysroot")
            }.standardOutput.asText.get().trim()
            val libDir = File(sysroot, "lib/rustlib/aarch64-linux-android/lib")
            if (libDir.listFiles { f -> f.name.startsWith("libprofiler_builtins-") && f.name.endsWith(".rlib") }.isNullOrEmpty()) {
                throw GradleException("-PxeniaPgo=generate: no profiler runtime (libprofiler_builtins-*.rlib) in $libDir")
            }
        }
    }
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
                    // One C++ runtime, linked statically, so the library holds a
                    // single unwinder: the JIT registers its frames (patch P16)
                    // with the unwinder that `throw` uses. libc++_shared.so brings
                    // a second, private unwinder that cannot see JIT frames, and a
                    // guest stack switch (XThread::Reenter) then aborts.
                    "-DANDROID_STL=c++_static",
                    "-DANDROID_PLATFORM=android-35",
                    "-DANDROID_SUPPORT_FLEXIBLE_PAGE_SIZES=ON",
                    "-DCMAKE_POLICY_VERSION_MINIMUM=3.5",
                )
                if (xeniaBaselineCpu) {
                    arguments += "-DXENIA_ANDROID_MARCH=armv8-a"
                }
                if (xeniaUpstreamDir != null) {
                    arguments += listOf(
                        "-DXENIA_UPSTREAM_DIR=${xeniaUpstreamDir.invariantSeparatorsPath}",
                        "-DXENIA_UPSTREAM_BUILD_DIR=${xeniaUpstreamBuildDir.invariantSeparatorsPath}",
                    )
                }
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
            version = xeniaCmakeVersion
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_21
        targetCompatibility = JavaVersion.VERSION_21
    }
}

// Compiles the patched upstream tree into static libraries with the same NDK,
// ABI and page-size settings as the wrapper build. One Release build serves
// both app variants: an unoptimised JIT and GPU backend are not usable.
val xeniaUpstreamBuild = xeniaUpstreamDir?.let { upstreamDir ->
    val sdkDir = androidComponents.sdkComponents.sdkDirectory.get().asFile
    fun sdkTool(name: String) =
        File(sdkDir, "cmake/$xeniaCmakeVersion/bin/$name${if (isWindowsHost) ".exe" else ""}")
            .invariantSeparatorsPath
    val ndkDir = File(sdkDir, "ndk/${libs.versions.ndk.get()}")
    val shaderCc = File(rootDir, "scripts/" + if (isWindowsHost) "xenia-shader-cc.cmd" else "xenia-shader-cc-py")

    val configure = tasks.register<Exec>("xeniaUpstreamConfigure") {
        // Ninja re-runs CMake itself when upstream's CMake files change.
        onlyIf { !File(xeniaUpstreamBuildDir, "build.ninja").exists() }
        doFirst {
            xeniaUpstreamBuildDir.mkdirs()
            // Upstream's xenia-build.py normally writes this header; the date is
            // pinned so the build stays reproducible (GATE-C10).
            File(xeniaUpstreamBuildDir, "version.h").writeText(
                """
                |// Generated by :emulator-core:xeniaUpstreamConfigure.
                |#ifndef GENERATED_VERSION_H_
                |#define GENERATED_VERSION_H_
                |#define XE_BUILD_BRANCH "fold7"
                |#define XE_BUILD_COMMIT "8f8d7a3c70a388715e58161fdddbc98f921d0b8a"
                |#define XE_BUILD_COMMIT_SHORT "8f8d7a3c7"
                |#define XE_BUILD_DATE "pinned"
                |#endif  // GENERATED_VERSION_H_
                |
                """.trimMargin(),
            )
        }
        environment("ANDROID_NDK_ROOT", ndkDir.invariantSeparatorsPath)
        commandLine(
            sdkTool("cmake"),
            "-S", upstreamDir.invariantSeparatorsPath,
            "-B", xeniaUpstreamBuildDir.invariantSeparatorsPath,
            "-G", "Ninja",
            "-DCMAKE_MAKE_PROGRAM=${sdkTool("ninja")}",
            "-DCMAKE_TOOLCHAIN_FILE=${File(ndkDir, "build/cmake/android.toolchain.cmake").invariantSeparatorsPath}",
            "-DANDROID_ABI=arm64-v8a",
            "-DANDROID_PLATFORM=android-35",
            "-DANDROID_STL=c++_static",  // the same runtime as the wrapper build
            "-DANDROID_SUPPORT_FLEXIBLE_PAGE_SIZES=ON",
            "-DCMAKE_BUILD_TYPE=Release",
            "-DCMAKE_POLICY_VERSION_MINIMUM=3.5",
            "-DXENIA_ENABLE_LTO=OFF",
            "-DXENIA_HOST_SHADER_CC=${shaderCc.invariantSeparatorsPath}",
            // Upstream's own default is the Fold 7 target.
            *(if (xeniaBaselineCpu) arrayOf("-DXENIA_ANDROID_MARCH=armv8-a") else emptyArray()),
        )
    }
    tasks.register<Exec>("xeniaUpstreamBuild") {
        dependsOn(configure)
        // The shader wrapper needs the NDK's glslc; slangc comes from SLANGC_PATH.
        environment("ANDROID_NDK_ROOT", ndkDir.invariantSeparatorsPath)
        commandLine(sdkTool("ninja"), "-C", xeniaUpstreamBuildDir.invariantSeparatorsPath, "all")
    }
}

tasks.configureEach {
    if (xeniaUpstreamBuild != null && name.startsWith("configureCMake")) {
        dependsOn(xeniaUpstreamBuild)
    }
    if (name.startsWith("buildCMakeDebug") || name.startsWith("configureCMakeDebug")) {
        dependsOn(cargoNdkBuildDebug)
    }
    if (name.startsWith("buildCMakeRelWithDebInfo") || name.startsWith("configureCMakeRelWithDebInfo") ||
        name.startsWith("buildCMakeRelease") || name.startsWith("configureCMakeRelease")) {
        dependsOn(cargoNdkBuildRelease)
    }
}
