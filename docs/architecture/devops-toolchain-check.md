# DevOps Toolchain Feasibility Check — Xenia Fold 7 APK (Phase 1)

| Field | Value |
|---|---|
| Author | DevOps Engineer |
| Date | 2026-12-20 (box clock, America/New_York) |
| Status | Phase 1 input for **Gate 2**. No repo code written. Everything below was run or fetched live on 2026-12-20 between 01:55 and 02:10 ET. |
| Consumers | Engineering Director, Principal Systems Architect (ADR-0006 Cross-LTO, `repo-layout.md` toolchain pins) |
| Scratch evidence | `/workspace/devops-scratch/xenia-fold7/` (throwaway probes, not repo code; see §6) |

Legend: **[V]** = verified by running it on this box. **[F]** = fetched live from the cited upstream URL. **[U]** = not verified, inference only.

---

## 0. TL;DR (decisions the Architect needs for Gate 2)

1. **NDK r29 exists and is stable: `29.0.14206865`** [F][V]. Its Clang is **LLVM 21.0.0 (clang-r563880c)**. Android **NDK r30 (`30.0.16248370`) is already stable too** and also ships Clang 21 (clang-r574158c); r31 is only at rc1. **The PRD/Plan pin to r29 is fine and buildable.**
2. **Cross-language ThinLTO verdict: current stable Rust does NOT work with NDK r29/r30.** Stable `rustc 1.100.1` bundles **LLVM 23.1.5**; linking its bitcode with NDK Clang 21 fails (`ld.lld: error: Invalid summary version 14. Version should be in the range [1-12]`) [V]. **Pin Rust `1.94.1` (LLVM 21.1.8)**: same LLVM *major* as the NDK, links cleanly with both r29 and r30, and the C and Rust code inline across the language boundary [V]. 1.91.0 (LLVM 21.1.2) also works [V]. 1.95.0 (LLVM 22.1.2) happened to link too [V], but it is a newer major than the NDK's Clang, so it is not a safe pin [U].
3. **AGP `9.5.3` + Gradle `9.9.4` + JDK `Temurin 21.0.13.1+2` + SDK CMake `4.4.5` (bundles Ninja 1.13.0) + cargo-ndk `4.1.2`** all built a native Android APK end to end on this box with NDK r29 [V].
4. **Two PRD/Plan conflicts to resolve:**
   - **NDK r29 only supports `ANDROID_PLATFORM` up to 35.** CMake with r29 hard-fails for `android-36` [V]. The Fold 7 shipped with Android 16 (API 36) [F: SamMobile] and the phone the build was run on reports Android 17 (API 37), so **`compileSdk/targetSdk = 36` is fine but `minSdk` must be ≤ 35 with r29** (or move to r30, which goes to API 37). The ADPF/Thermal NDK calls the PRD needs (`AThermal_*` is API 30, `AThermal_getThermalHeadroom` is API 31 per the r29 `thermal.h` [V]) are all within the API 35 headers.
   - **`lto = "fat"` in the Cargo release profile (work-breakdown M6) and Cross-Language ThinLTO are mutually exclusive in the same artifact.** With `-C linker-plugin-lto`, rustc leaves the crate as bitcode and the *final clang/lld link* does ThinLTO (rustc's own fat LTO does not run) [V]. Plan two release configs: (A) Rust fat LTO + C-ABI boundary (default, safest), (B) cross-language ThinLTO via `linker-plugin-lto` (attempted, falls back to A). See §2.4.
5. **Box state: almost nothing is installed** (no JDK, SDK/NDK, CMake, Ninja, rustup, cargo-ndk, LLVM tools, Docker/Podman, zip). Only a system `rustc 1.85.1` (too old for cargo-ndk 4.1.2, MSRV 1.86) and binutils 2.44 exist. Docker is **not installed**; I did **not** install it (see §1.3). Everything needed is downloadable (network works) and I already proved a complete pinned toolchain under `/workspace/devops-scratch/xenia-fold7/`.
6. **Binary-audit scripts are written and were run against positive and negative controls** (real SVE, 4 KB-aligned, `-lvulkan` binaries) and against real NDK/Rust/AGP output, so they catch violations and show no false positives on 170k+ instructions of real code (§3).
7. **Deterministic unsigned APK: proven on a probe project** (AGP 9.5.3, NDK r29, CMake): two clean builds in different directories gave byte-identical unsigned APKs once `-ffile-prefix-map` was added; without it, the native `.so` differed (§3.4).

---

## 1. Shared box audit and M0 provisioning plan

### 1.1 Host and resources [V]

| Item | Value |
|---|---|
| OS / arch | Debian GNU/Linux 13 (trixie), kernel 6.12.115+, **x86_64** (`uname -a`, `/etc/os-release`). PID 1 is `tini` (box is itself a container/VM). |
| User | `box` (uid 1000), **passwordless `sudo` works** |
| CPU / RAM | **8 vCPU, 15 GiB RAM**, no swap |
| Disk | `/` 128 GB (6.0 GB used, **122 GB free**); `/workspace` 125 GB (2.7 GB used before my probes, **116 GB free** then; my scratch tree is ~15 GB incl. NDK/Rust downloads, see §6) |
| Network | Outbound HTTPS works (dl.google.com, static.rust-lang.org, crates.io, github.com, services.gradle.org, maven, adoptium) |
| Kernel features | `overlay`, `cgroup2`, `fuse` present; unprivileged user namespaces work (`unshare -U -r true` OK); no `/dev/kvm` (so no accelerated Android emulator) |

### 1.2 Installed vs missing [V]

| Tool | Status | Detail |
|---|---|---|
| Java / JDK (`java`, `javac`, `JAVA_HOME`, `/usr/lib/jvm`) | **MISSING** | none. apt candidate `openjdk-21-jdk-headless 21.0.13.1+2-1~deb13u1` exists |
| Android SDK (`ANDROID_HOME`, `ANDROID_SDK_ROOT`, `sdkmanager`, `adb`, `~/Android`) | **MISSING** | env unset; `/opt` has only `anyvnc google sand sand-managed` (not Android) |
| Android NDK (`ndk-build`, `ANDROID_NDK_*`) | **MISSING** | |
| CMake / Ninja / make / g++ | **MISSING** (`gcc 14.2.0` only) | apt: cmake 3.31.6, ninja-build 1.12.1 |
| Rust | `rustc 1.85.1`, `cargo 1.85.1` (distro build, `/usr/bin`) | **no rustup**, no `aarch64-linux-android` target, **no cargo-ndk**. 1.85.1 < cargo-ndk 4.1.2 MSRV 1.86 |
| LLVM / Clang (`clang`, `ld.lld`, `llvm-objdump`, `llvm-readelf`) | **MISSING** | NDK ships LLVM **21** versions of all of them (used by my scripts); apt only has LLVM 19 |
| binutils | `readelf`, `objdump`, `nm`, `strip` = **GNU binutils 2.44** | host-only `objdump` (x86 build) cannot disassemble AArch64; use NDK `llvm-objdump`. `readelf` is fine for ELF headers. |
| Docker / Podman / Buildah | **MISSING** | no `/var/run/docker.sock`. apt candidates: docker.io 26.1.5, podman 5.4.2, buildah 1.39.3 |
| Python 3.13.5, git 2.47.3, curl 8.14.1, wget, sha256sum, jq, unzip 6.00, Node 24.24.0 | present | |
| `zip`, `xz` (`xz-utils`), `xxd`, `pip3`, `zipalign`, `apksigner`, `aapt2`, `gradle`, `qemu-aarch64` | **MISSING** | `xz` is missing so `tar xf *.tar.xz` fails: use Python `tarfile`, rustup, or `apt install xz-utils` |

### 1.3 Docker feasibility on this box [V partial]

- **Not installed, not tested, and I did not install it.** Installing a container runtime changes the shared box for every agent, and Gate 2 is not approved.
- Favourable: apt candidates exist, passwordless sudo, overlayfs + cgroup2 + user namespaces are available. Unfavourable: PID 1 is `tini` (we are already inside a container/VM), no `/dev/kvm`, so a nested `dockerd` may need extra privileges. **Rootless `podman` is the more likely thing to work; it is [U] until tried.**
- **Recommendation:** treat the container as the *release/CI artifact* (`docker/Dockerfile.build` is already in the Architect's `repo-layout.md`) but **do not depend on Docker for day-to-day M0 on this box.** Build natively with the pinned archives (§1.4); the Dockerfile installs the **identical pinned archives** (same URLs and hashes as §2.6), so native and container builds cannot drift. Ask the Engineering Director whether installing podman (`sudo apt install podman`) is approved in M0 so the Dockerfile can be built and a "container == native" hash comparison run.

### 1.4 M0 provisioning plan

Persistence rule: put toolchains in a **non-special folder under `/workspace`** (e.g. `/workspace/toolchains/xenia-fold7/`). `/opt` or `~` are not guaranteed to survive a box replacement, and `dist`/`build`/`out`/`coverage`/`target`/leading-dot cache dirs under `/workspace` are lost on replacement, so **no toolchain, `CARGO_HOME`, `RUSTUP_HOME` or `GRADLE_USER_HOME` may live in a dir with those names** (use `/workspace/toolchains/...`, not `.cargo`/`.gradle`/`target`). Build outputs (`build/`, `target/`) are rebuildable and may stay in the repo.

| Component | Where | How (all pinned, hash-verified) | Native vs container |
|---|---|---|---|
| apt packages | system | `sudo apt-get install -y zip xz-utils xxd make g++ git ca-certificates` (`cmake`/`ninja`/`clang` come from the SDK/NDK instead) | both |
| JDK | `toolchains/jdk-21.0.13.1+2` | Temurin tarball (SHA-256 in §2.6) | both |
| Android SDK | `toolchains/android-sdk` | cmdline-tools `24.0` (`commandlinetools-linux-17093898_latest.zip`), then `sdkmanager "platforms;android-36" "build-tools;36.0.0" "build-tools;37.0.0" "cmake;4.4.5" "ndk;29.0.14206865" "platform-tools"`. **Licence acceptance (`sdkmanager --licenses`) is a human/legal act; I did not run it.** My probe unpacked the same archives manually with checksum verification, which AGP accepted. | both |
| Gradle | wrapper in repo | `distributionUrl=…gradle-9.9.4-bin.zip` + `distributionSha256Sum=b2e9488498a2495d12f499d55c9a16fc48b1961ef051d384e13276e333de9f9b` | both |
| Rust | `RUSTUP_HOME`/`CARGO_HOME` under `toolchains/` | `apt install rustup` (1.27.1) or rustup-init, then `rust-toolchain.toml` with `channel = "1.94.1"`, components `rustfmt clippy rust-src llvm-tools` (as in `rust-toolchain.toml`), target `aarch64-linux-android` (miri needs a nightly: separate dated pin, see §4.7) | both |
| cargo-ndk | `CARGO_HOME/bin` | `cargo install cargo-ndk --version 4.1.2 --locked` (built OK on rustc 1.94.1 in ~1 min) [V] | both |
| LLVM tools | from NDK `toolchains/llvm/prebuilt/linux-x86_64/bin` | `llvm-objdump`, `llvm-readelf`, `llvm-nm`, `llvm-profdata`, `llvm-cov`, `llvm-ar` (all LLVM 21.0.0). No separate LLVM install. | both |
| zipalign / apksigner / aapt2 | `build-tools/37.0.0` (zipalign supports `-P 16`) | from SDK | both |
| Docker/Podman | n/a | see §1.3 | container only |

Not needed yet: `adb` + physical device (none attached), Android emulator (no KVM).

---

## 2. Live-verified pinned toolchain matrix

### 2.1 Pins

| Component | Pin | Verified how | Source |
|---|---|---|---|
| **Android NDK** | **r29 = `29.0.14206865`** (stable channel). Linux zip 783,549,481 B, SHA-1 `87e2bb7e9be5d6a1c6cdf5ec40dd4e0c6d07c30b` | Listed in the official SDK manifest; downloaded, SHA-1 matched, ran its `clang --version` | https://dl.google.com/android/repository/repository2-3.xml , https://dl.google.com/android/repository/android-ndk-r29-linux.zip |
| NDK Clang / LLVM | **Clang 21.0.0**, `Android (13989888, +pgo, +bolt, +lto, +mlgo, based on r563880c)`, llvm-project `5e96669f0607…`; bundled `llvm-objdump` reports LLVM 21.0.0 | [V] `clang --version`, `llvm-objdump --version` | in-zip `CHANGELOG.md`: "Updated LLVM to clang-r563880c" |
| NDK 16 KB page alignment | **Default in r29**: a `.so` built with **no** `max-page-size` flag has all PT_LOAD `Align 0x4000` | [V] plain `aarch64-linux-android35-clang -shared` → `llvm-readelf -lW` shows `0x4000`. Still pass `-Wl,-z,max-page-size=16384` explicitly as belt-and-braces; the 4 KB control (`-z max-page-size=4096`) correctly shows `0x1000` | local |
| NDK r29 max API | **sysroot/headers top out at API 35** (`api-level.h` highest define `__ANDROID_API_V__ 35`; highest wrapper `aarch64-linux-android35-clang`). `ANDROID_PLATFORM=android-36` → **CMake error "android-36 is above the maximum supported version 35"** | [V] | local |
| Newer NDK (info) | **r30 = `30.0.16248370`** stable (zip 738,633,529 B, SHA-1 `5107f898313790e449e87eee2183d9a20602dee9`, Clang 21.0.0 clang-r574158c, sysroots up to **API 37**); **r31 = `31.0.16996043-rc1`** (rc only); r28c = `28.2.13676358` | [V] r30 downloaded and inspected; r31/r28c from manifest only | manifest, r30 `CHANGELOG.md` |
| **AGP** | **9.5.3** (latest stable; 9.6.0-rc01 and 9.7.0-alpha01 are pre-release) | [F] Google Maven metadata; [V] built with it | https://dl.google.com/android/maven2/com/android/tools/build/gradle/maven-metadata.xml |
| AGP 9.5 requirements | **max API 37; min/default Gradle 9.6.0; Build-Tools 36.0.0; JDK 17 min/default; default NDK 28.2.13676358 (we must override with `ndkVersion = "29.0.14206865"`)** | [F] | https://developer.android.com/build/releases/about-agp and the AGP 9.5 release-notes page |
| **Gradle** | **9.9.4** (latest stable, built 2026-12-10), `distributionSha256Sum` `b2e9488498a2495d12f499d55c9a16fc48b1961ef051d384e13276e333de9f9b` | [F] `services.gradle.org/versions/current`; [V] AGP 9.5.3 + Gradle 9.9.4 + JDK 21 built release APKs. AGP's floor is 9.6.0; 9.6.0 itself not run [U]. | https://services.gradle.org/versions/current |
| **JDK** | **Temurin 21.0.13.1+2 (LTS)**, tarball SHA-256 `bb8a93f9ae6e7a693b2b721e85dbeff26ae1a77447985a8d7afcdd9c7cf6222e`. AGP needs ≥17; Temurin 25.0.5.1+2 (LTS) also exists [U for this build]. | [F] Adoptium API; [V] used for all probe builds | https://api.adoptium.net/v3/assets/latest/21/hotspot |
| **compileSdk / targetSdk** | **36** (Android 16 API level; the phone the build was run on reports Android 17, API 37). `platforms;android-36` exists; AGP 9.5 supports up to 37; `android-37.0` is also stable in the SDK repo. | [F]/[V] built with compileSdk 36 | manifest; SamMobile "Galaxy Z Fold 7 … One UI 8 / Android 16" |
| **minSdk** | **≤ 35 required with NDK r29** (r30 would lift this to ≤ 37). Suggest 35 (Android 15) if the Architect wants the newest NDK API headers; the ADPF/Thermal APIs in the PRD are ≤ API 33 (AThermal_getThermalHeadroom = 31 [V]; APerformanceHint API level not re-checked [U]). | [V] CMake rejects 36 | local |
| **Build-Tools** | **36.0.0** (AGP default/min); **37.0.0** also available (I used its `zipalign`) | [F][V] | manifest |
| **CMake** | **`cmake;4.4.5` from the Android SDK manager** (newest in the SDK repo; AGP-driven build with `externalNativeBuild.cmake.version = "4.4.5"` worked) with bundled **Ninja 1.13.0**. Upstream Kitware latest is v4.5.2 (2026-12-18) and upstream Ninja v1.13.2; neither is in the SDK repo. Debian apt has cmake 3.31.6 / ninja 1.12.1. | [V] cmake 4.4.5 + Ninja 1.13.0 configured and built with the NDK r29 toolchain file | manifest; GitHub releases API |
| CMake 4 caveat | CMake ≥ 4.0 **removed compatibility with `cmake_minimum_required < 3.5`**; third-party submodules (xenia-edge deps, …) may break. Fallbacks: `-DCMAKE_POLICY_VERSION_MINIMUM=3.5` or pin `cmake;3.31.6` (also in the SDK). **Decide after the M0.1 compile spike.** | [U] | CMake 4.0 release notes |
| **Rust (stable today)** | `rustc 1.100.1 (20ddd0171 2026-11-25)`, **LLVM 23.1.5**, cargo 0.101.0; `aarch64-linux-android` rust-std available | [V] ran `rustc -vV` from the official tarball | https://static.rust-lang.org/dist/channel-rust-stable.toml |
| **Rust (recommended pin)** | **`1.94.1`** (released 2026-03-26; rustc commit date 2026-03-25), **LLVM 21.1.8**, cargo 1.94.1 | [V] `rustc -vV`; component sha256 checked against the channel manifest | https://static.rust-lang.org/dist/channel-rust-1.94.1.toml |
| **cargo-ndk** | **4.1.2** (2025-08-09, latest, not yanked, MSRV rustc 1.86, crate checksum `903cc87cda6ab7a2ff82a74065e1c2ae5baa869546b32eb4aacabcc6ed5a670f`). Flags: `-t arm64-v8a`, `-P/--platform` (default **21**: always pass `-P`), `-o jniLibs`, `--link-builtins`, `--link-libcxx-shared` | [V] `cargo install cargo-ndk --version 4.1.2 --locked` then `cargo ndk -t arm64-v8a -P 35 -o jniLibs build --release --locked` produced a 16 KB-aligned, SVE-free `.so` containing LSE (`ldadd`) | https://crates.io/api/v1/crates/cargo-ndk |
| Kotlin (info) | Kotlin Gradle plugin latest on Maven Central **2.5.0**; AGP 9.5 docs show 2.4.10 in their example. AGP 9 has built-in Kotlin support. Kotlin/Compose pins are the Frontend/Architect call; **not tested** by me. | [F] | repo1.maven.org kotlin-gradle-plugin metadata |

### 2.2 Which Rust version has which LLVM (the whole alignment question)

I read `RELEASES.md` of `rust-lang/rust` and then ran `rustc -vV` on the actual official tarballs:

| rustc | LLVM (`rustc -vV`) | Verified | Note |
|---|---|---|---|
| 1.87 – 1.90 | LLVM 20 | [F] RELEASES.md only | "Update to LLVM 20" landed in 1.87 |
| **1.91.0** (2025-10-30) | **21.1.2** | [V] | first LLVM-21 Rust ("Update to LLVM 21") |
| 1.92, 1.93 | 21.x | [F] RELEASES.md only | |
| **1.94.1** (2026-03-26) | **21.1.8** | [V] | **last LLVM-21 Rust** |
| **1.95.0** (2026-04-16) | **22.1.2** | [V] | "Update to LLVM 22" |
| 1.96 – 1.98 | 22.x | [F] RELEASES.md only | |
| **1.100.1** (2026-11-27, **stable now**) | **23.1.5** | [V] | "Update to LLVM 23" landed in 1.99 |

NDK r29 and r30 Clang both report "**21.0.0**" (Android snapshots clang-r563880c and clang-r574158c); the NDK's own LLVM tools report 21.0.0. So the matching Rust window is **1.91.0 – 1.94.1**.

### 2.3 Empirical cross-language ThinLTO matrix [V]

Test: a `#![no_std]` Rust staticlib (`rs_add` calls a C function `c_mul`) built with `--target aarch64-linux-android -C opt-level=3 -C panic=abort -C linker-plugin-lto`, linked with the NDK's own `aarch64-linux-android35-clang -flto=thin -fuse-ld=lld -shared` together with a C file that calls `rs_add`. Script: `lto-test/run.sh` in the scratch dir.

| rustc (LLVM) | + NDK r29 (Clang 21, r563880c) | + NDK r30 (Clang 21, r574158c) |
|---|---|---|
| 1.91.0 (21.1.2) | LINK OK | LINK OK |
| **1.94.1 (21.1.8)** | **LINK OK** | **LINK OK** |
| 1.95.0 (22.1.2) | LINK OK (tiny test; bitcode from a newer major is not guaranteed readable) | LINK OK (same caveat) |
| **1.100.1 (23.1.5)** | **FAIL**: `ld.lld: error: Invalid summary version 14. Version should be in the range [1-12].` | **FAIL** (same error) |

Proof the cross-language optimisation happened (1.94.1 + r29): the C function `entry(x) = rs_add(x,3)` where `rs_add(a,b) = c_mul(a,b) + a` disassembles to just `lsl w0, w0, #2; ret`, i.e. the Rust function *and* the C function it calls were inlined into the C caller. A fuller test with a `std` staticlib (`Vec`, `panic=abort`) also linked and audited clean [V].

### 2.4 Verdict and concrete pinning options for ADR-0006

**Verdict: Cross-language ThinLTO is feasible on NDK r29 only if Rust is pinned to the LLVM-21 window (recommended `1.94.1`). It is not feasible with today's stable (1.100.1).**

| Option | Pin | Result | Cost / risk |
|---|---|---|---|
| **A (recommended)** | NDK **r29** + Rust **1.94.1** (LLVM 21.1.8) | Cross-LTO links today [V] | rustc is ~8 months behind stable; no new Rust features after 1.94; security fixes need explicit bumps within 1.94.x. rustc's LLVM (21.1.8) is a later point release than the NDK snapshot (21.0.0 r563880c): bitcode compatibility is by major version, not guaranteed in the future; **keep the C-ABI fallback in CI** and run the link test on every toolchain bump. |
| B | NDK **r30** + Rust 1.94.1 | Same result [V] | r30 allows minSdk up to 37 and has newer Clang fixes (e.g. LTO + nested exception handler segfault Issue 2073, ARM `-O3` hang Issue 2215, miscompile Issue 2225); but PRD/Plan say r29. Reasonable to propose to the Director as a Gate-2 decision. |
| C | NDK r29 + Rust 1.91.0 (LLVM 21.1.2) | Works [V] | oldest; no advantage over A |
| D (fallback, no pin needed) | NDK r29 + **current stable Rust** | **No cross-LTO.** Rust fat LTO inside the Rust staticlib, C++ links it through the batched C ABI. | Matches the PRD's FR-GATE-2 wording ("Cross-language ThinLTO is attempted with fallback"). No toolchain constraint. |
| E | wait for an NDK with a newer Clang | r31 is rc1 only; its Clang not inspected [U] | n/a |

**Cargo/LTO interaction [V]:** with `-C linker-plugin-lto` (config B), rustc emits bitcode and clang/lld performs *ThinLTO* at the final `.so` link. `-C lto=fat` in the same build is effectively ignored (the crate stays bitcode; I inspected the archive members). `lto = "fat"` **without** linker-plugin-lto gives native objects and no cross-language inlining. So the repo should have **two release profiles/RUSTFLAGS sets**, selected by a CI variable, not one profile that tries to do both:

```toml
# Cargo.toml (workspace)
[profile.release]            # config A: fat LTO, C-ABI boundary (default)
opt-level = 3
lto = "fat"
codegen-units = 1
panic = "abort"
debug = "line-tables-only"   # split symbols are extracted later; strip happens in AGP

[profile.release-xlto]       # config B: cross-language ThinLTO (needs Rust 1.94.x + NDK Clang 21)
inherits = "release"
lto = "thin"                 # rustc side only emits bitcode; clang/lld does the real ThinLTO
```
```bash
# Config B flags (exact):
export CARGO_ENCODED_RUSTFLAGS=$(printf '%s\x1f' -Clinker-plugin-lto -Cembed-bitcode=yes \
  -Ctarget-feature=+crc,+dotprod,+fp16,+lse,-sve,-sve2 --remap-path-prefix=$PWD=/src)
cargo ndk -t arm64-v8a -P 35 -o emulator-core/src/main/jniLibs build --profile release-xlto --locked   # staticlib = bitcode
# CMake side (C/C++ and the final link of libxenia_android_core.so):
#   add_compile_options(-flto=thin)                       # C/C++ emit ThinLTO bitcode
#   add_link_options(-flto=thin -fuse-ld=lld -Wl,-z,max-page-size=16384)
#   target_link_libraries(xenia_android_core PRIVATE <path>/libxenia_android_runtime.a)
```

Flag details: `-C target-feature=+crc,+dotprod,+fp16,+lse,-sve,-sve2` is accepted by rustc 1.94.1 without warnings and the resulting `.so` contains LSE atomics (`ldadd`) and zero SVE [V]. C/C++: `-march=armv8.7-a+crc+dotprod+fp16+lse` is accepted by NDK r29 Clang (`+nosve` is redundant: no armv8.x base enables SVE) [V]. `-flto=thin -fuse-ld=lld` are required on the **link** line, not only the compile line. In config B the `cargo ndk build --profile release-xlto` invocation itself was **not** run as written (I ran the equivalent `rustc` flags directly and `cargo ndk build --release` for config A) [U for the exact cargo spelling].

**PGO note** [U]: Rust PGO (`-Cprofile-use`) needs `llvm-profdata` from the **same LLVM as rustc** (rustup component `llvm-tools`, LLVM 21.1.8 for 1.94.1); C++ PGO uses the NDK `llvm-profdata` (LLVM 21.0.0). Keep the two profile sets separate. The NDK includes `llvm-profdata` and `llvm-cov` [V]. Not exercised.

### 2.5 Architect/PRD configuration items checked against reality

| Item | Finding |
|---|---|
| "16 KiB flags" in `emulator-core/build.gradle.kts` | Default in NDK r29 already; keep `-Wl,-z,max-page-size=16384` and `-DANDROID_SUPPORT_FLEXIBLE_PAGE_SIZES=ON` anyway (harmless, protects against a downgrade to r27/r28). |
| `.cargo/config.toml` `+crc,+dotprod,+fp16,+lse,-sve,-sve2, 16 KiB` | Accepted by rustc 1.94.1. The Rust final link goes through cargo-ndk's NDK clang wrapper, which inherits the 16 KB default [V: cdylib `0x4000`]. |
| `useLegacyPackaging = true` | In the probe APK the `.so` files are **DEFLATED** (the installer extracts them). Consequence: **APK zip 16 KB alignment of `.so` entries does not apply**, and `zipalign -c -P 16 -v 4` reports `OK - compressed` [V]. ELF `PT_LOAD` alignment is what matters and is audited (§3.1). If the project ever switches to `useLegacyPackaging = false`, the stored-offset check in the script covers it. |
| "xbyak_aarch64 has SVE emitters" (UPSTREAM-AUDIT) | The audit scans *decoded instructions in executable sections*, not strings/symbols, so SVE-capable emitter code does not trip it (no false positive on the 172k-instruction `libc++_shared.so` or on Rust/NEON code). JIT-emitted code is invisible to a static scan: the planned Capstone runtime test is still required. |
| GATE-C4 wording ("`readelf -l` every LOAD `0x4000`") | The script accepts any multiple of 0x4000 and also checks `offset ≡ vaddr (mod align)`. An exact-`0x4000` one-liner is in §3.1. |

### 2.6 Download pins (for the Dockerfile and a `provision-toolchain.sh`)

| Artifact | URL | Hash |
|---|---|---|
| NDK r29 | https://dl.google.com/android/repository/android-ndk-r29-linux.zip | SHA-1 `87e2bb7e9be5d6a1c6cdf5ec40dd4e0c6d07c30b` (manifest; matched locally) |
| Android cmdline-tools 24.0 | https://dl.google.com/android/repository/commandlinetools-linux-17093898_latest.zip | SHA-1 `004febf4fc1c08a429c3a8bb9811ce5b48c69652` (manifest; not downloaded) |
| build-tools 37.0.0 | https://dl.google.com/android/repository/build-tools_r37_linux.zip | SHA-1 `70954e99f4c3d9d46ee70fa32624672fe7cd6ebe` (matched) |
| build-tools 36.0.0 / platform android-36 / cmake 4.4.5 | via `sdkmanager`; I fetched them with checksum verification from the manifest | |
| Gradle 9.9.4 | https://services.gradle.org/distributions/gradle-9.9.4-bin.zip | SHA-256 `b2e9488498a2495d12f499d55c9a16fc48b1961ef051d384e13276e333de9f9b` (matched) |
| Temurin 21.0.13.1+2 | https://github.com/adoptium/temurin21-binaries/releases/download/jdk-21.0.13.1%2B2/OpenJDK21U-jdk_x64_linux_hotspot_21.0.13.1_2.tar.gz | SHA-256 `bb8a93f9ae6e7a693b2b721e85dbeff26ae1a77447985a8d7afcdd9c7cf6222e` (matched) |
| rustc 1.94.1 / rust-std aarch64-linux-android | https://static.rust-lang.org/dist/channel-rust-1.94.1.toml lists the exact `dist/2026-03-26/…` URLs | per manifest; matched |
| cargo-ndk 4.1.2 | `cargo install cargo-ndk --version 4.1.2 --locked` | crate sha256 `903cc87c…a670f` |

---

## 3. CI binary-audit commands (host Linux x86_64)

All tools come from the NDK (`$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64/bin`) and build-tools, so the CI container needs no extra LLVM. The full tested script is in §3.5; below are the individual commands and the reasoning. Mapping to the Architect's `scripts/ci/` names: `check-elf-16kb.sh` = `CHECKS=C4,APK`, `check-zero-sve.sh` = `CHECKS=C5`, `check-no-libvulkan.sh` = `CHECKS=C6` (the `CHECKS` env var selects checks; default is all).

### 3.1 16 KB ELF alignment (GATE-C4)

Quick one-liner (exact `0x4000`, what the PRD literally says), per `.so`:
```bash
NDKBIN=$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64/bin
WORK=$(mktemp -d); unzip -q app-release-unsigned.apk 'lib/*' -d "$WORK"
find "$WORK/lib" -name '*.so' | sort | while read -r so; do
  "$NDKBIN/llvm-readelf" -lW "$so" | awk -v f="$so" '$1=="LOAD" && $NF!="0x4000"{print "FAIL "f" LOAD align "$NF; bad=1} END{exit bad}'
done
```
(GNU `readelf -lW` prints the same columns, so `readelf -lW "$so" | awk '$1=="LOAD"{print $NF}'` also works with the box's binutils 2.44.) The Python in §3.5 is the CI version: it parses `Elf64_Phdr` directly (no tool dependency), requires `e_machine == AArch64`, every `PT_LOAD p_align` a multiple of 0x4000, and `p_offset ≡ p_vaddr (mod p_align)`.

APK zip alignment (matters only for **stored** `.so`; with `useLegacyPackaging=true` they are deflated):
```bash
"$ANDROID_HOME/build-tools/37.0.0/zipalign" -c -P 16 -v 4 app-release-unsigned.apk   # exit 0 and "Verification successful"
```
**Verified behaviour:** deflated `.so` → `OK - compressed`; a hand-made APK with a stored `.so` at offset 148 → `BAD - 148`, exit 1; after `zipalign -f -P 16 4` the same lib sits at 16384 and passes [V]. `zipalign -c -v 4` also checks 4-byte alignment of *all* stored entries, which AGP-built APKs satisfy (my hand-made APK failed that on its manifest, which is a synthetic-APK artefact).

### 3.2 Zero SVE / SVE2 / SME (GATE-C5)

How it works and why it is safe:
- LLVM 21's AArch64 disassembler decodes SVE **even without** `--mattr` (verified: default decode of `libsve.so` shows `whilelt p0.s`, `ld1w { z0.s }`). I still pass `--mattr=+all` (accepted, no warning) so a future tool update cannot silently change decoding.
- `--no-show-raw-insn` removes the hex-encoding column.
- Matching is done **only on the mnemonic and operand fields**, after deleting `<symbol>` annotations and `// comment`s. Symbols such as `<z0_symbol_neon>` or `<p0_dot>` and hex immediates therefore never match.
- Operand regex: `z0–z31`, `p0–p15`, `pn0–pn15` (SVE2.1/SME2 predicate-as-counter), `za*`, `zt0`, each requiring a non-alphanumeric boundary on both sides. NEON `v0–v31`, `q/d/s/h/b` scalars, `x/w` never match.
- SVE instructions that only use **scalar** registers have no `z/p` operand (e.g. `rdvl x0, #1`, `cntd x1`, `addvl sp, sp, #-1`, `incw x2`, `uqdecb x3`, `ctermeq`), so a mnemonic list catches them: `rdvl addvl addpl rdsvl addsvl addspl ctermeq ctermne rdffr setffr smstart smstop cnt[bhwd] (sq|uq)?(inc|dec)[bhwdp] cntp ptrue(s) pfalse while{lt,le,lo,ls,gt,ge,hi,hs,rw,wr}`. Plain NEON `cnt v0.8b` and FEAT_CSSC `cnt x0, x1` do **not** match because the SVE forms carry a `b/h/w/d` suffix.
- Undecodable words (`<unknown>` / `.inst` in code) are also failures (could be an extension newer than LLVM 21's decoder).

Manual triage one-liner (prints each offending instruction; empty output = clean):
```bash
#!/usr/bin/env bash
# manual triage helper: prints every SVE/SVE2/SME instruction in one .so (no output == clean)
llvm-objdump -d --no-show-raw-insn --mattr=+all "$1" | awk -F'\t' '
  /^ +[0-9a-f]+:/ { m=$2; o=$3; sub(/\/\/.*$/,"",o); gsub(/<[^>]*>/,"",o)
    if (m ~ /^(rdvl|addvl|addpl|rdsvl|addsvl|addspl|ctermeq|ctermne|rdffr|setffr|smstart|smstop|cntp|ptrues?|pfalse)$/ ||
        m ~ /^cnt[bhwd]$/ || m ~ /^(sq|uq)?(inc|dec)[bhwdp]$/ || m ~ /^while(lt|le|lo|ls|gt|ge|hi|hs|rw|wr)$/ ||
        o ~ /(^|[^A-Za-z0-9_.#])(z([0-9]|[12][0-9]|3[01])|p([0-9]|1[0-5])|pn([0-9]|1[0-5])|za[0-9]*[hv]?|zt0)([^0-9A-Za-z_]|$)/) print }'
```

**Controls (run on this box with NDK r29)** [V]:

| Binary | Expected | Got |
|---|---|---|
| `-march=armv9-a+sve2` C file using SVE intrinsics (`whilelt`, `ld1w`, `st1w`, `add z0.s, p0/m`, `incw`) | FAIL | FAIL: 6 hits |
| Hand-written asm: `rdvl`, `cntd`, `addvl`, `incw`, `uqdecb`, `ctermeq`, `smstart`, `smstop` (scalar-only SVE/SME) | FAIL | FAIL: 8 hits |
| NEON + dotprod C file whose functions are named `z0_symbol_neon` / `p0_dot` (symbol false-positive bait) | PASS | PASS (68 insns) |
| NDK r29 `libc++_shared.so` (172,182 instructions) | PASS | PASS |
| Rust `std` cdylib from cargo-ndk, fat LTO + LSE flags (52,110 insns) | PASS | PASS |

### 3.3 Zero direct `libvulkan.so` DT_NEEDED (GATE-C6)

PRD NG-5 and GATE-C6: `libvulkan.so` is never a `DT_NEEDED` entry and `VK_NO_PROTOTYPES=1` is set. The Vulkan loader is the Android system loader, opened at run time with `dlopen("libvulkan.so")` by the Rust runtime (ADR-0011); `libadrenotools` is not in the tree.
```bash
for so in "$WORK"/lib/arm64-v8a/*.so; do
  if "$NDKBIN/llvm-readelf" -d "$so" | grep -E '\(NEEDED\).*\[libvulkan(\.so(\.[0-9]+)*)?\]'; then echo "FAIL $so links libvulkan"; bad=1; fi
  # belt and braces: undefined vkXxx dynamic symbols mean Vulkan prototypes were linked
  "$NDKBIN/llvm-nm" -D --undefined-only "$so" | grep -E '^\s*U vk[A-Z]' && { echo "FAIL $so imports vk* symbols"; bad=1; }
done; exit "${bad:-0}"
```
Controls [V]: a `-lvulkan` binary → FAIL (`DT_NEEDED=['libvulkan.so'] undefined vk* symbols=['vkGetInstanceProcAddr']`); a library that only `dlopen("libvulkan.so")`s → PASS. The check covers **every** `.so` in the APK. The Turnip `libvulkan_freedreno.so` is not an APK `lib/` entry (user-imported or bundled as a ZIP asset), so it is outside this gate; `turnip_loader`'s SHA-256 check covers it. Caveat: the audit sees ELF dependencies, not string literals; the system loader opened with `dlopen("libvulkan.so")` at run time is the baseline (ADR-0011) and passes this gate.

### 3.4 Deterministic unsigned APK (GATE-C10 / OQ-8(a))

**What I measured** (AGP 9.5.3, Gradle 9.9.4, JDK 21, NDK r29, CMake 4.4.5, `useLegacyPackaging=true`, two clean `assembleRelease` runs, **different absolute directories**, 3 s apart) [V]:

| Config | Result |
|---|---|
| Baseline, no path remapping | **NOT identical**: sha256 `921311f1…` vs `d1c851d3…`. `apk_diff.py` shows the only differing entry is `lib/arm64-v8a/libprobe.so` (CRC differs; I attribute it to build/source paths leaking into the native binary but did not bisect the section). Entry order, 1981-01-01 zip timestamps, `classes.dex`, resources and manifest were identical. |
| + `-ffile-prefix-map` for source, build dir and NDK, `-Wl,--build-id=sha1` | **BYTE-IDENTICAL**, `cmp` clean, sha256 `3adaf211eac841e645e6927573fbec033a704e0fe4e33b8ca7ab5ef4febf3337` |
| Same, via `repro_check.sh` (fresh `git clone` into two different dirs, `SOURCE_DATE_EPOCH` = commit time) | **REPRODUCIBLE**, sha256 `f055446edb3792724eda568014d7a5c8b70080f2db04b98fc9612c2303f4582e` |

Honest limits: the probe has one tiny C file and no Rust, Compose, R8 or PGO. I did **not** isolate whether AGP honours `SOURCE_DATE_EPOCH` (AGP already writes fixed zip times). The `isPreserveFileTimestamps/isReproducibleFileOrder` block below was applied in the probe but is not what stabilised the APK (AGP writes the APK itself); it matters for Gradle-built AARs/JARs/ZIPs such as the `:emulator-core` AAR and the driver ZIP asset. The APK contains `META-INF/version-control-info.textproto` (git revision), so **compare builds of the same commit only**. Rust/PGO/Compose determinism is [U] until M0/M6.

Root `build.gradle.kts` (Gradle 9 API; `fileMode/dirMode` are deprecated in favour of `filePermissions/dirPermissions`):
```kotlin
allprojects {
  tasks.withType<AbstractArchiveTask>().configureEach {
    isPreserveFileTimestamps = false
    isReproducibleFileOrder = true
    filePermissions { unix("rw-r--r--") }
    dirPermissions { unix("rwxr-xr-x") }
  }
}
```
`CMakeLists.txt` (every native target):
```cmake
add_compile_options(-ffile-prefix-map=${CMAKE_SOURCE_DIR}=/src -ffile-prefix-map=${CMAKE_BINARY_DIR}=/build
                    -ffile-prefix-map=${ANDROID_NDK}=/ndk -Wdate-time)
add_link_options(-Wl,--build-id=sha1 -Wl,-z,max-page-size=16384)
```
Rust (`.cargo/config.toml` or `CARGO_ENCODED_RUSTFLAGS`) [U beyond the probe]: `--remap-path-prefix=$PWD=/src`, `--remap-path-prefix=$CARGO_HOME=/cargo`, `--remap-path-prefix=$RUSTUP_HOME=/rustup`, build with `--locked` (`cargo vendor` + `--frozen` for the release), `CARGO_INCREMENTAL=0`, `codegen-units=1`. Environment for the release container: `SOURCE_DATE_EPOCH=$(git log -1 --format=%ct)`, `TZ=UTC`, `LC_ALL=C`, image pinned by digest, Gradle `--no-daemon --no-build-cache --no-configuration-cache`. Signing is a separate final step (OQ-8(a)); hash the **unsigned** APK.

Two-build comparison (`repro_check.sh` below does this end to end; the essence):
```bash
export SOURCE_DATE_EPOCH=$(git log -1 --format=%ct)
for n in 1 2; do git clone -q . /tmp/repro/p$n/src && (cd /tmp/repro/p$n/src && ./gradlew --no-daemon --no-build-cache clean assembleRelease) ; sleep 2; done
A=/tmp/repro/p1/src/app/build/outputs/apk/release/app-release-unsigned.apk; Bp=/tmp/repro/p2/src/app/build/outputs/apk/release/app-release-unsigned.apk
sha256sum $A $Bp; cmp $A $Bp && echo REPRODUCIBLE
```
On mismatch run `apk_diff.py A.apk B.apk` (below): it names the entry and the reason (order, mtime, CRC, size, extra field, mode).

### 3.5 Tested CI scripts (copy into `scripts/ci/` after Gate 2)

Tested against all controls above, the probe APK, and cargo-ndk output. Requires `ANDROID_NDK_ROOT` (r29 dir), optional `ANDROID_ZIPALIGN` (build-tools 37.0.0 `zipalign`), Python ≥ 3.9. Exit 0 = pass, 1 = violation. Master copies: `/workspace/devops-scratch/xenia-fold7/ci/`.

**`apk_audit.py`** (GATE-C4/C5/C6 + APK packaging; `CHECKS=C4,C5,C6,APK` selects checks; `--legacy-packaging` asserts `.so` entries are deflated):
```python
#!/usr/bin/env python3
"""Xenia Fold 7 binary audit: GATE-C4 (16 KB ELF), GATE-C5 (zero SVE/SVE2/SME), GATE-C6 (no libvulkan DT_NEEDED)
plus APK-level native-lib packaging checks.

usage: apk_audit.py <app.apk | dir-with-.so> [--legacy-packaging] [--keep-going]
env:   ANDROID_NDK_ROOT (required, NDK r29 dir)   ANDROID_ZIPALIGN (optional path to build-tools zipalign)
exit:  0 = all green, 1 = at least one violation, 2 = usage / tool error
"""
import os, re, struct, subprocess, sys, tempfile, zipfile, pathlib

PAGE = 0x4000
NDK = os.environ.get("ANDROID_NDK_ROOT") or os.environ.get("ANDROID_NDK_HOME")
if not NDK: sys.exit("ANDROID_NDK_ROOT not set")
BIN = pathlib.Path(NDK) / "toolchains/llvm/prebuilt/linux-x86_64/bin"
OBJDUMP, READELF, NM = (str(BIN / t) for t in ("llvm-objdump", "llvm-readelf", "llvm-nm"))

CHECKS = set(os.environ.get("CHECKS", "C4,C5,C6,APK").split(","))   # e.g. CHECKS=C5 for check-zero-sve.sh
failures = []
def fail(check, f, msg):
    failures.append((check, f, msg)); print(f"FAIL [{check}] {f}: {msg}")
def ok(check, f, msg=""):
    print(f"ok   [{check}] {f} {msg}")

# ---------- A. 16 KB ELF alignment (GATE-C4) ----------
def check_elf_align(path, name):
    with open(path, "rb") as fh:
        eh = fh.read(64)
        if eh[:4] != b"\x7fELF": return fail("C4", name, "not an ELF file")
        if eh[4] != 2 or eh[5] != 1: return fail("C4", name, "not ELF64 little-endian")
        e_machine = struct.unpack_from("<H", eh, 18)[0]
        if e_machine != 183: return fail("C4", name, f"e_machine={e_machine}, expected 183 (AArch64)")
        e_phoff, = struct.unpack_from("<Q", eh, 32); e_phentsize, e_phnum = struct.unpack_from("<HH", eh, 54)
        fh.seek(e_phoff); loads = []
        for _ in range(e_phnum):
            p_type, p_flags, p_off, p_vaddr, p_paddr, p_filesz, p_memsz, p_align = struct.unpack("<IIQQQQQQ", fh.read(e_phentsize)[:56])
            if p_type == 1: loads.append((p_off, p_vaddr, p_align))
    if not loads: return fail("C4", name, "no PT_LOAD segments")
    bad = [(hex(a), hex(o), hex(v)) for o, v, a in loads if a < PAGE or a % PAGE or (o - v) % a]
    if bad: fail("C4", name, f"PT_LOAD align/offset not 16KB-clean (align,off,vaddr)={bad}")
    else: ok("C4", name, "PT_LOAD align=" + ",".join(hex(a) for _, _, a in loads))

# ---------- B. zero SVE / SVE2 / SME instructions (GATE-C5) ----------
# Parsed from llvm-objdump --no-show-raw-insn text:  "    4590:\t<mnemonic>\t<operands> // comment".
# Detection is done on OPERANDS/MNEMONICS only, after stripping "<symbol>" annotations and "//" comments,
# so symbol names such as <z0_symbol_neon> or <p0_dot> can never match.
INSN = re.compile(r"^\s+[0-9a-f]+:\s*(.*)$")
SVE_REG = re.compile(r"(?<![A-Za-z0-9_.#])(?:z(?:[0-9]|[12][0-9]|3[01])(?![0-9A-Za-z_])"      # z0..z31 (also z0.s, z0[1])
                     r"|p(?:[0-9]|1[0-5])(?![0-9A-Za-z_])"                                      # p0..p15 (also p0.b, p0/z, p0/m)
                     r"|pn(?:[0-9]|1[0-5])(?![0-9A-Za-z_])"                                     # predicate-as-counter (SVE2.1/SME2)
                     r"|za(?:[0-9]+[hv]?)?(?![0-9A-Za-z_])|zt0(?![0-9A-Za-z_]))")                # SME ZA / ZT0
SVE_MNEM = re.compile(r"^(?:rdvl|addvl|addpl|rdsvl|addsvl|addspl|ctermeq|ctermne|rdffr|setffr|smstart|smstop"
                      r"|cnt[bhwd]|cnt[bhwd]|(?:sq|uq)?(?:inc|dec)[bhwdp]|cntp|ptrues?|pfalse"
                      r"|while(?:lt|le|lo|ls|gt|ge|hi|hs|rw|wr))$")
def scan_sve(path, name):
    cmd = [OBJDUMP, "-d", "--no-show-raw-insn", "--mattr=+all", str(path)]
    p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, errors="replace")
    n = sve = unknown = 0; hits = []
    for line in p.stdout:
        m = INSN.match(line)
        if not m: continue
        body = m.group(1).split("//", 1)[0]
        body = re.sub(r"<[^>]*>", "", body).strip()
        if not body: continue
        n += 1
        mnem, _, ops = body.partition("\t") if "\t" in body else body.partition(" ")
        mnem = mnem.strip(); ops = ops.strip()
        if mnem in ("<unknown>", ".inst"): unknown += 1; hits.append(("UNDECODABLE", line.strip())); continue
        if SVE_MNEM.match(mnem) or SVE_REG.search(ops):
            sve += 1
            if len(hits) < 8: hits.append(("SVE", line.strip()))
    err = p.stderr.read(); rc = p.wait()
    if rc != 0: return fail("C5", name, f"llvm-objdump exit {rc}: {err[:200]}")
    if n == 0: return fail("C5", name, "disassembly produced 0 instructions (no .text? wrong tool?)")
    if sve or unknown:
        fail("C5", name, f"{sve} SVE/SVE2/SME insns, {unknown} undecodable words in {n} insns; first hits: " + " | ".join(f"{k}: {v}" for k, v in hits[:5]))
    else: ok("C5", name, f"{n} insns scanned, 0 SVE/SVE2/SME")

# ---------- C. no direct libvulkan DT_NEEDED (GATE-C6) ----------
NEEDED = re.compile(r"\(NEEDED\)\s+Shared library: \[(.+?)\]")
def check_vulkan(path, name):
    dyn = subprocess.run([READELF, "-d", str(path)], capture_output=True, text=True)
    needed = NEEDED.findall(dyn.stdout)
    bad = [n for n in needed if re.match(r"^libvulkan(\.so(\.[0-9]+)*)?$", n)]
    # belt and braces: undefined dynamic symbols vkXxx mean prototypes were linked (VK_NO_PROTOTYPES missing)
    nm = subprocess.run([NM, "-D", "--undefined-only", str(path)], capture_output=True, text=True).stdout
    vk = sorted({l.split()[-1].split("@")[0] for l in nm.splitlines() if re.match(r"^\s*U\s+vk[A-Z]", l)})
    if bad or vk: fail("C6", name, f"DT_NEEDED={bad} undefined vk* symbols={vk[:6]}")
    else: ok("C6", name, "NEEDED=" + ",".join(needed))

# ---------- D. APK packaging of native libs ----------
def check_zip(apk, legacy):
    z = zipfile.ZipFile(apk)
    so = [i for i in z.infolist() if i.filename.startswith("lib/") and i.filename.endswith(".so")]
    abis = {i.filename.split("/")[1] for i in so}
    if abis != {"arm64-v8a"}: fail("APK", apk, f"ABI dirs {sorted(abis)}; expected exactly ['arm64-v8a']")
    with open(apk, "rb") as fh:
        for i in so:
            fh.seek(i.header_offset); lh = fh.read(30)
            nlen, xlen = struct.unpack_from("<HH", lh, 26); data_off = i.header_offset + 30 + nlen + xlen
            stored = i.compress_type == zipfile.ZIP_STORED
            if legacy and stored: fail("APK", i.filename, "STORED but useLegacyPackaging=true expects DEFLATED (extracted at install)")
            elif stored and data_off % PAGE: fail("APK", i.filename, f"stored .so data offset {data_off} not 16KB aligned")
            else: ok("APK", i.filename, "stored@%d (16KB-aligned)" % data_off if stored else "deflated (legacy packaging, install-time extraction; zip alignment N/A)")
    za = os.environ.get("ANDROID_ZIPALIGN")
    if za:
        r = subprocess.run([za, "-c", "-P", "16", "-v", "4", apk], capture_output=True, text=True)
        out = (r.stdout + r.stderr).strip()
        if r.returncode == 0: ok("APK", "zipalign -c -P 16 -v 4", out.splitlines()[-1])
        else: fail("APK", "zipalign -c -P 16 -v 4", out[-300:])

def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]; legacy = "--legacy-packaging" in sys.argv
    if len(args) != 1: sys.exit(__doc__)
    src = pathlib.Path(args[0])
    with tempfile.TemporaryDirectory() as td:
        if src.is_file() and zipfile.is_zipfile(src):
            if "APK" in CHECKS: check_zip(str(src), legacy)
            zipfile.ZipFile(src).extractall(td, members=[n for n in zipfile.ZipFile(src).namelist() if n.startswith("lib/") and n.endswith(".so")])
            root = pathlib.Path(td)
        elif src.is_file(): root = src.parent
        else: root = src
        libs = [src] if (src.is_file() and not zipfile.is_zipfile(src)) else sorted(root.rglob("*.so"))
        if not libs: fail("APK", str(src), "no .so files found"); 
        for so in libs:
            name = str(so.relative_to(root))
            if "C4" in CHECKS: check_elf_align(so, name)
            if "C6" in CHECKS: check_vulkan(so, name)
            if "C5" in CHECKS: scan_sve(so, name)
    print(f"\n{len(failures)} violation(s)"); sys.exit(1 if failures else 0)
main()
```

**`repro_check.sh`** (GATE-C10):
```bash
#!/usr/bin/env bash
# GATE-C10 / G-11 / OQ-8(a): two independent clean builds from the same commit, in DIFFERENT directories,
# must give a byte-identical UNSIGNED release APK.
# usage: repro_check.sh <git-repo-dir> [apk path relative to repo root]
# env:   GRADLE_CMD (default ./gradlew)   KEEP=1 keep workdirs
set -euo pipefail
SRC=$(realpath "${1:?repo dir}")
APK_REL=${2:-app/build/outputs/apk/release/app-release-unsigned.apk}
GRADLE_CMD=${GRADLE_CMD:-./gradlew}
export SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(git -C "$SRC" log -1 --format=%ct HEAD)}   # commit time, never wall clock
export TZ=UTC LC_ALL=C
OUT=$(mktemp -d /tmp/repro.XXXXXX); trap '[ "${KEEP:-0}" = 1 ] || rm -rf "$OUT"' EXIT
for n in 1 2; do
  D="$OUT/run$n/p$n/src"                                          # deliberately different absolute paths
  mkdir -p "$(dirname "$D")"
  git clone -q --no-hardlinks "$SRC" "$D"
  git -C "$D" submodule update -q --init --recursive 2>/dev/null || true
  ( cd "$D" && $GRADLE_CMD --no-daemon --no-build-cache --no-configuration-cache --console=plain clean assembleRelease )
  cp "$D/$APK_REL" "$OUT/build$n.apk"
  [ "$n" = 1 ] && sleep 2                                         # make wall-clock leaks visible
done
sha256sum "$OUT/build1.apk" "$OUT/build2.apk"
if cmp -s "$OUT/build1.apk" "$OUT/build2.apk"; then
  echo "REPRODUCIBLE: sha256=$(sha256sum "$OUT/build1.apk" | cut -d' ' -f1)"
else
  echo "NOT REPRODUCIBLE - differing entries:"; python3 "$(dirname "$0")/apk_diff.py" "$OUT/build1.apk" "$OUT/build2.apk" || true
  KEEP=1; exit 1
fi
```

**`apk_diff.py`**:
```python
#!/usr/bin/env python3
"""apk_diff.py A.apk B.apk : explain WHY two unsigned APKs differ (entry order, timestamps, CRC, size, extra fields)."""
import sys, zipfile, hashlib
a, b = (zipfile.ZipFile(p) for p in sys.argv[1:3])
ia, ib = a.infolist(), b.infolist()
na, nb = [i.filename for i in ia], [i.filename for i in ib]
rc = 0
if na != nb:
    rc = 1; print("ENTRY ORDER/NAMES differ"); print("  only in A:", sorted(set(na) - set(nb))[:10]); print("  only in B:", sorted(set(nb) - set(na))[:10])
    if sorted(na) == sorted(nb): print("  same set, different order (-> isReproducibleFileOrder / dex / resource ordering)")
db = {i.filename: i for i in ib}
for i in ia:
    j = db.get(i.filename)
    if not j: continue
    d = []
    if i.date_time != j.date_time: d.append(f"mtime {i.date_time} vs {j.date_time}")
    if i.CRC != j.CRC: d.append(f"CRC {i.CRC:08x} vs {j.CRC:08x} (CONTENT differs)")
    if i.file_size != j.file_size: d.append(f"size {i.file_size} vs {j.file_size}")
    if i.compress_type != j.compress_type: d.append("compress_type")
    if i.extra != j.extra: d.append("extra field")
    if i.external_attr != j.external_attr: d.append(f"unix mode {i.external_attr>>16:o} vs {j.external_attr>>16:o}")
    if d: rc = 1; print(f"DIFF {i.filename}: " + "; ".join(d))
print("IDENTICAL entry metadata+content" if rc == 0 else "DIFFERENCES FOUND"); sys.exit(rc)
```

Local usage:
```bash
export ANDROID_NDK_ROOT=/path/to/ndk/29.0.14206865 ANDROID_ZIPALIGN=/path/to/build-tools/37.0.0/zipalign
python3 scripts/ci/apk_audit.py app/build/outputs/apk/release/app-release-unsigned.apk --legacy-packaging
CHECKS=C4,C5,C6 python3 scripts/ci/apk_audit.py <dir-with-arm64-v8a-.so-files>     # pre-APK, M0 per-commit gate
```

---

## 4. Risks and caveats for the Director and Architect

1. **Rust pin vs "latest stable":** cross-LTO forces Rust 1.94.1 (about 8 months old). Needs an explicit decision in ADR-0006: accept the old pin, or ship config D (no cross-LTO) on current stable. Either way keep the fallback job green.
2. **minSdk ≤ 35 on NDK r29.** If the Architect wants `minSdk = 36` (Fold 7 only), switch to NDK r30 (also Clang 21, same Rust pin works) or call API-36-only NDK APIs via `dlsym`.
3. **CMake 4.x vs old third-party `cmake_minimum_required`.** Unknown until the M0.1 spike; two cheap fallbacks in §2.1.
4. **Docker unavailable today.** The native pinned toolchain under `/workspace/toolchains` is the M0 path; the Dockerfile reuses the same pins. Approval needed to install podman/docker if we want to prove container ≡ native.
5. **A static scan cannot see JIT output** or SVE hidden in data blobs; the Capstone runtime test stays mandatory. It also cannot see third-party `.so` added later at runtime (Turnip driver ZIP), which `turnip_loader` must police.
6. **No device and no KVM on this box:** the checks here prove ELF, ISA and packaging properties only. They do not prove runtime behaviour on Oryon (SELinux for JIT, thermals).
7. **`miri` needs a nightly toolchain** and is not part of the 1.94.1 stable pin; pin a dated nightly separately for GATE-C3 (not verified here).
8. **SDK licence acceptance** (`sdkmanager --licenses`) must be done by a human; my probe did not accept any licence prompt.
9. **`version-control-info` in the APK** ties the unsigned hash to the git commit; the CI hash check must run on a clean checkout.
10. **PRD tension (FYI):** G-10 says "release builds use fat LTO and PGO" while FR-GATE-2 says "cross-language ThinLTO attempted with fallback". §2.4 shows how both are expressible (two configs).

---

## 5. Gate 2 pins requested from the Principal Systems Architect

- Choose Rust **1.94.1** (config A/B) or accept no cross-LTO (D); record in ADR-0006.
- Choose **NDK r29 vs r30** and the resulting **minSdk** (≤ 35 for r29).
- Choose **Gradle 9.9.4** (tested) vs the AGP floor 9.6.0 (untested).
- Confirm **CMake 4.4.5** vs fallback 3.31.6 after the M0.1 spike.
- Confirm that the `scripts/ci/` gate scripts may be thin wrappers around `apk_audit.py` (one tested implementation) rather than three independent shell scripts.

---

## 6. Evidence log (re-runnable)

Scratch tree: `/workspace/devops-scratch/xenia-fold7/` (outside the project repo; ~15 GB; safe to delete after Gate 2, or keep `ndk-r29`, `sdk`, `jdk`, `gradle`, `rust-1.94.1`, `cargo-home`, `ci`). `source /workspace/devops-scratch/xenia-fold7/env.sh` puts the verified toolchain on `PATH` for the M0.1 compile spike.

| Evidence | Path (under the scratch tree) |
|---|---|
| SDK manifest snapshot (NDK/CMake/build-tools versions) | `repo2-3.xml` |
| Rust stable manifest, 1.94.1 manifest | `rust-stable.toml`, `ch-1.94.1.toml` |
| Rust release notes (LLVM per version) | `RELEASES.md` |
| Cross-LTO matrix script + outputs | `lto-test/run.sh`, `lto-test/link-*.err` (the 1.100.1 failures) |
| `std` cross-LTO + fat/plugin-lto bitcode inspection | `lto-test2/` |
| Audit controls (SVE, 4 KB, -lvulkan, dlopen, scalar-SVE asm) | `audit-test/out/` |
| cargo-ndk 4.1.2 end to end | `cargo-probe/` |
| AGP probe project, baseline vs reproducible APKs | `sample-app/`, `sample-app2/`, `apk-build{1,2}-baseline.apk`, `apk-build{1,2}-repro.apk`, `repro-check.log` |
| CI scripts | `ci/apk_audit.py`, `ci/apk_diff.py`, `ci/repro_check.sh`, `ci/sve_oneliner.sh` |

### Sources fetched live (2026-12-20)
- Android SDK repository manifest: https://dl.google.com/android/repository/repository2-3.xml
- NDK zips (CHANGELOG.md and source.properties inside are the source of truth; the web revision-history page omits r30): https://dl.google.com/android/repository/android-ndk-r29-linux.zip , https://dl.google.com/android/repository/android-ndk-r30-linux.zip , https://developer.android.com/ndk/downloads/revision_history
- AGP: https://developer.android.com/build/releases/about-agp , https://developer.android.com/build/releases/gradle-plugin , https://dl.google.com/android/maven2/com/android/tools/build/gradle/maven-metadata.xml
- Gradle: https://services.gradle.org/versions/current
- Rust: https://static.rust-lang.org/dist/channel-rust-stable.toml , https://static.rust-lang.org/dist/channel-rust-1.94.1.toml , https://raw.githubusercontent.com/rust-lang/rust/master/RELEASES.md
- cargo-ndk: https://crates.io/api/v1/crates/cargo-ndk , https://github.com/bbqsrc/cargo-ndk
- JDK: https://api.adoptium.net/v3/assets/latest/21/hotspot
- CMake/Ninja upstream: https://api.github.com/repos/Kitware/CMake/releases/latest , https://api.github.com/repos/ninja-build/ninja/releases/latest
- Fold 7 software: https://www.sammobile.com/news/samsung-galaxy-z-fold-7-flip-7-one-ui-8-android-16/

---

## 7. Build properties and build host at milestone M4

The pins in this document match `gradle/libs.versions.toml`, `gradle/wrapper/gradle-wrapper.properties`, `rust-toolchain.toml`, `scripts/ci/toolchain-pins.env` and `docker/Dockerfile.build`. The M4 build host is Windows 11 with NDK r29 (`29.0.14206865`), SDK CMake `3.31.6`, JDK 21, Gradle `9.9.4`, Rust `1.94.1` with `aarch64-linux-android`, `cargo-ndk` and the Slang shader compiler from the Vulkan SDK (`SLANGC_PATH`); `scripts/xenia-shader-cc.cmd` wraps the shader compiler script on Windows, and the Rust host tests run under WSL. Commands and results: `m4-verification.md`.

Gradle properties (`-P<name>=<value>`), all optional unless noted:

| Property | Effect |
|---|---|
| `xeniaUpstreamDir` | Patched `xenia-edge` checkout (or environment variable `XENIA_UPSTREAM_DIR`). Required to link the core; without it the library builds with `host/host_stub.cc` and every host call returns `XE_STATUS_CORE_NOT_LINKED` (-18). |
| `xeniaUpstreamBuildDir` | Build tree for the upstream static libraries; reused when it exists. One directory per CPU baseline. |
| `xeniaCmakeVersion` | SDK CMake version; the Gradle default is the catalog's `4.4.5`, and the M4 build host passes `3.31.6`. |
| `xeniaBaselineCpu=true` | Plain ARMv8.0 build (`-march=armv8-a`, Rust `-crc,-dotprod,-fp16,-lse`) for the Android emulator, whose arm64 translator lacks the extensions the Fold 7 build uses. Not a performance build. |
| `xeniaSideloadSigning=true` | Signs the release APK with the machine's Android debug key so it can be sideloaded; the default release output is unsigned (ADR-0010). |
| `xeniaReleaseProfile=cross-lto` | Cross-language LTO Rust profile (default `fat-fallback`). |
