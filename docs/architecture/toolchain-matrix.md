# Toolchain Matrix & Box Feasibility Snapshot

| Field | Value |
|---|---|
| Document | Pinned Toolchain Matrix (Phase 1 deliverable — locked for Gate 2) |
| Target ABI | `arm64-v8a` ONLY (Snapdragon 8 Elite / Oryon Gen 2, **no SVE/SVE2**; the phone the build was run on reports 4 KiB kernel pages, and every ELF segment is 16 KiB aligned so the APK loads on either) |
| DevOps Verification Status | **Incorporated** — All pins, flags, and build paths below are live-verified on this box per [devops-toolchain-check.md](devops-toolchain-check.md) (DevOps Engineer, 2026-12-20). |
| Build Host at M4 | Windows 11, NDK r29 (`29.0.14206865`), SDK CMake `3.31.6` (selected with `-PxeniaCmakeVersion=3.31.6`), JDK 21, Gradle `9.9.4`, Rust `1.94.1` with `aarch64-linux-android`, `cargo-ndk`, the Slang shader compiler from the Vulkan SDK (`SLANGC_PATH`; `scripts/xenia-shader-cc.cmd` wraps the shader compiler script). Rust host tests run under WSL. Commands and results: [m4-verification.md](m4-verification.md). |
| Native Box Layout | `/workspace/toolchains/` (`jdk-21/`, `android-sdk/`, `RUSTUP_HOME`/`CARGO_HOME`); Docker/Podman is not installed on this box, so M0 uses the native pinned toolchain and `docker/Dockerfile.build` mirrors the exact same pins. |

---

## 1. Live-Verified Pinned Toolchain Matrix

| Component | Locked Pin | Verified Details & Rationale |
|---|---|---|
| **Android NDK** | **NDK r29 (`29.0.14206865`)** (SHA-1 `87e2bb7e9be5d6a1c6cdf5ec40dd4e0c6d07c30b`) | Ships **Clang/LLVM 21.0.0** (`clang-r563880c`); 16 KiB ELF `PT_LOAD` alignment is default; sysroot tops out at **API 35** (honors Gate 1 r29 pin). **Upgrade path:** NDK r30 (`30.0.16248370`, Clang 21, API 37) if an API-36-only native symbol is ever needed later. |
| **Android SDK Levels** | `compileSdk = 36`, `targetSdk = 36`, **`minSdk = 35`**, `ANDROID_PLATFORM = android-35` | Zero API-36-only native NDK symbols are required (`AThermal_*` = API 30/31, `APerformanceHint` = API 33, `memfd_create` = API 30, AAudio = API 27). Avoids NDK r29's CMake hard-fail on `android-36` while `minSdk = 35` (Android 15) covers the phone the build was run on (Android 17, API 37). |
| **Android Build-Tools** | `build-tools;36.0.0` + `build-tools;37.0.0` | `36.0.0` for AGP 9.5 baseline; `37.0.0` supplies `zipalign -P 16`, `apksigner`, `aapt2`. |
| **Android Gradle Plugin (AGP)** | **`9.5.3`** | Live-verified end-to-end on this box. **Must explicitly set `ndkVersion = "29.0.14206865"`** (AGP 9.5.3 defaults to NDK `28.2.13676358`). |
| **Gradle** | **`9.9.4`** (SHA-256 `b2e9488498a2495d12f499d55c9a16fc48b1961ef051d384e13276e333de9f9b`) | Live-verified end-to-end with AGP 9.5.3 + NDK r29 via `gradle-wrapper.properties`. |
| **JDK** | **Temurin OpenJDK `21.0.13.1+2`** (SHA-256 `bb8a93f9ae6e7a693b2b721e85dbeff26ae1a77447985a8d7afcdd9c7cf6222e`) | Installed under `/workspace/toolchains/jdk-21`. |
| **CMake / Ninja** | **SDK `cmake;4.4.5`** (bundles Ninja `1.13.0`) with **`-DCMAKE_POLICY_VERSION_MINIMUM=3.5`** | Live-verified end-to-end by DevOps on this box. `-DCMAKE_POLICY_VERSION_MINIMUM=3.5` prevents CMake 4.x errors on older `cmake_minimum_required < 3.5` in `xenia-edge` submodules. **Fallback:** SDK `cmake;3.31.6`, selected with `-PxeniaCmakeVersion=3.31.6` (the Gradle default is `libs.versions.cmake`, `4.4.5`). |
| **Rust Toolchain** | **Rust `1.94.1` (LLVM `21.1.8`)** via `rust-toolchain.toml` + separate dated nightly pin for `cargo miri test` | Matches NDK r29 Clang LLVM major **21**, enabling Cross-Language ThinLTO (`-C linker-plugin-lto`) with zero bitcode mismatch. Current stable Rust `1.100.1` (LLVM 23.1.5) fails with `ld.lld: error: Invalid summary version 14`. Components in `rust-toolchain.toml`: `rustfmt`, `clippy`, `rust-src`, `llvm-tools`; target: `aarch64-linux-android` (profile `minimal`). |
| **`cargo-ndk`** | **`4.1.2`** (always passing **`-P 35`**) | Built and verified on Rust `1.94.1` (`cargo install cargo-ndk --version 4.1.2 --locked`). |
| **LLVM Audit / PGO Tools** | NDK r29 `toolchains/llvm/prebuilt/linux-x86_64/bin/` (LLVM 21.0.0) + rustup `llvm-tools` (LLVM 21.1.8) | NDK provides `llvm-objdump`, `llvm-readelf`, `llvm-profdata` (C++ PGO); rustup `llvm-tools` provides `llvm-profdata` for Rust PGO. No separate LLVM install needed. |
| **FFI crates** | None | No FFI-generator crate (`cxx`, `bindgen`, `cbindgen`) is used. The only external crates are those [ADR-0012](adr/0012-external-rust-crate-policy.md) allows, pinned in `Cargo.lock`. The control plane is `extern "C"` (`xe_rt_*`, `xenia_android_ffi.h`) and the emulator host is `xe_host_*` (`xenia_host.h`). |
| **Upstream Xenia Core** | `has207/xenia-edge`, branch `edge`, commit `8f8d7a3c70a388715e58161fdddbc98f921d0b8a`, plus the patch queue in `third_party/patches/xenia/` (listed in its `README.md`) | Verified in `UPSTREAM-AUDIT.md` (`ADR-0001`); fallback: `xenia-canary @ 1abdb0bb`. |
| **`xbyak_aarch64`** | `59c6a7e7368cd2dbb07c46abe83239ace4d58849` (v1.1.3-12) | Submodule inside `xenia-edge`. |
| **`libadrenotools`** | Pin: `bylaws/libadrenotools @ 8fae8ce254dfc1344527e05301e43f37dea2df80` + `liblinkernsbypass @ aa3975893d83ef1bc84c321ec60c65fbf1287887` | **Not vendored** in the tree. A hooked loader is required to use the bundled Turnip package; the system loader is the baseline (`ADR-0004`, `ADR-0011`). |
| **C++ runtime** | `-DANDROID_STL=c++_static` | The native library links the C++ runtime statically; the APK does not contain `libc++_shared.so`. |
| **Google Oboe** | Pin: release `1.9.3` | **Not vendored**; audio output uses AAudio directly (`audio_pipeline`, `host_audio.cc`). |
| **Mesa Turnip A8xx** | Mesa commit **>= `901c006e67bd5e467071c3643a95a618215b1020`** (Mesa 26.3.2+, MRs **39874, 44838, 46551**) | Bundled ZIP SHA-256 status: **pinned** (`27e400a39cae06ac22695d74b837449868f712c679662c5793776bd575eca3bd`, `turnip-a8xx-v26.0.0-rc08`, entry library `vulkan.ad08xx.so`; see `app/src/main/assets/drivers/driver-manifest.json`). |

---

## 2. Mandatory Compiler, Linker & Release Profile Flags (`arm64-v8a`)

### Rust (`emulator-core/src/main/rust/.cargo/config.toml` & `Cargo.toml`)
Two distinct release profiles are required because `lto = "fat"` and `-C linker-plugin-lto` cannot share one build (`ADR-0006`):

```toml
# emulator-core/src/main/rust/Cargo.toml
[profile.release-fat-fallback]  # Fallback: Rust fat LTO + batched C ABI (always kept green in CI)
inherits = "release"
opt-level = 3
lto = "fat"
codegen-units = 1
panic = "abort"
debug = "line-tables-only"      # Split DWARF archived before AGP strip

[profile.release-cross-lto]     # Primary: Cross-Language ThinLTO with NDK r29 Clang 21
inherits = "release"
opt-level = 3
lto = "thin"                    # rustc emits bitcode; clang/lld runs ThinLTO across Rust+C++
codegen-units = 1
panic = "abort"
debug = "line-tables-only"
```

- **Common Rust flags (always active for `aarch64-linux-android`):**
  `-C target-feature=+crc,+dotprod,+fp16,+lse,-sve,-sve2 -C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-Wl,-z,common-page-size=16384 --remap-path-prefix=$PWD=/src`
- **Additional flags for `release-cross-lto`:**
  `-C linker-plugin-lto -C embed-bitcode=yes` via `cargo ndk -t arm64-v8a -P 35 build --profile release-cross-lto --locked`.

### C / C++ (NDK r29 Clang 21 via `cmake/android-ndk.cmake`)
```cmake
add_compile_definitions(VK_NO_PROTOTYPES=1 XE_ARCH_ARM64=1)
add_compile_options(
  -march=${XENIA_ANDROID_MARCH}   # default armv8.7-a+crc+dotprod+fp16+lse
  -ffile-prefix-map=${CMAKE_SOURCE_DIR}=/src
)
# Cross-LTO builds add -flto=thin to both compile and link lines (+ -fuse-ld=lld)
add_link_options(
  -Wl,-z,max-page-size=16384
  -Wl,-z,common-page-size=16384
  -Wl,--build-id=sha1
)
# Also pass -DANDROID_SUPPORT_FLEXIBLE_PAGE_SIZES=ON and -DCMAKE_POLICY_VERSION_MINIMUM=3.5
```

## 2.1 Gradle Properties

Set on the Gradle command line (`-P<name>=<value>`); all are optional unless noted.

| Property | Effect |
|---|---|
| `xeniaUpstreamDir` | Path of the patched `xenia-edge` checkout (the environment variable `XENIA_UPSTREAM_DIR` is the alternative). **Required to link the core**; without it `libxenia_android_core.so` builds with `host/host_stub.cc` and every host call returns `XE_STATUS_CORE_NOT_LINKED` (-18). |
| `xeniaUpstreamBuildDir` | Build tree for the upstream static libraries (default `emulator-core/build/xenia-upstream/arm64-v8a`); reused when it exists. Use a separate directory per CPU baseline. |
| `xeniaCmakeVersion` | SDK CMake version (default `libs.versions.cmake`, `4.4.5`); the M4 build host passes `3.31.6`. |
| `xeniaBaselineCpu=true` | Android emulator test build: plain ARMv8.0 (`-march=armv8-a` through `XENIA_ANDROID_MARCH`, Rust `-crc,-dotprod,-fp16,-lse`), because the emulator image's arm64 translator does not implement the extensions the Fold 7 build uses. Never ship it as the performance build. |
| `xeniaSideloadSigning=true` | Signs the release build with the machine's Android debug key so the optimized build can be sideloaded; the default release output is unsigned (`ADR-0010`). |
| `xeniaReleaseProfile=cross-lto` | Rust/C++ cross-language LTO profile (default `fat-fallback`). |

Example (optimized, sideloadable): `gradlew :app:assembleRelease -PxeniaUpstreamDir=<tree> -PxeniaUpstreamBuildDir=<dir> -PxeniaCmakeVersion=3.31.6 -PxeniaSideloadSigning=true`. The `debug` variant links the unoptimized Rust profile and an unoptimized host; judge framerate on `release`. Outputs: `app/build/outputs/apk/debug/app-debug.apk` and `app/build/outputs/apk/release/app-release.apk`.

---

## 3. Shared Box Provisioning Summary (from `devops-toolchain-check.md`)

- **Hardware:** Debian 13 (trixie), 8 vCPUs, **15 GiB RAM** (0 swap), **116 GiB free on `/workspace`** (cap link jobs to `-j4` during LTO links).
- **Pre-installed on box:** `git 2.47.3`, `python3 3.13.5`, `uv 0.13.8`, GNU binutils `2.44`, system `rustc 1.85.1` (too old for `cargo-ndk 4.1.2`, MSRV 1.86).
- **M0 provisioning target (`/workspace/toolchains/`):** DevOps already proved every download and build end-to-end under scratch; M0 promotes the exact pinned artifacts into `/workspace/toolchains/` (Temurin JDK `21.0.13.1+2`, Android SDK + NDK r29 `29.0.14206865` + CMake `4.4.5` + Build-Tools `36.0.0`/`37.0.0`, `rustup` + Rust `1.94.1` + dated nightly for Miri + `cargo-ndk 4.1.2`, `cargo-audit`, `gitleaks`). Note: Android SDK license acceptance (`sdkmanager --licenses`) requires human sign-off.
