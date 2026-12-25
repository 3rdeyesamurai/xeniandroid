# syntax=docker/dockerfile:1
# Dockerfile.build — reproducible build container for Xenia Fold 7 APK (M0.0).
#
# Build context = repository root:   docker build -f docker/Dockerfile.build -t xf7-build .
# (the root-level 'Dockerfile' is a symlink to this file)
#
# This image installs EXACTLY what scripts/ci/provision-toolchains.sh installs natively under /workspace/toolchains
# (it runs that very script), so the native box and the container cannot drift:
#   Temurin JDK 21.0.13.1+2 | Gradle 9.9.4 | Android SDK: platforms;android-36, build-tools 36.0.0 + 37.0.0,
#   cmake 4.4.5 (+ Ninja 1.13.0), platform-tools 37.0.3, NDK r29 29.0.14206865 (Clang/LLVM 21.0.0) |
#   rustup + Rust 1.94.1 (LLVM 21.1.8) + aarch64-linux-android + rustfmt/clippy/rust-src/llvm-tools |
#   dated nightly with miri (GATE-C3 only) | cargo-ndk 4.1.2 | cargo-audit | gitleaks
# Every download is SHA-256 verified against scripts/ci/toolchain-pins.env. The ARG block below mirrors those pins;
# 'scripts/ci/ci-local.sh --check-toolchain' fails if it drifts from toolchain-pins.env.
#
# ANDROID SDK LICENSES (human decision, NOT made here): nothing in this file or in provision-toolchains.sh runs
# 'sdkmanager --licenses', writes <sdk>/licenses/*, or otherwise records acceptance of the Android SDK / NDK
# license terms. The archives are checksum-verified and unpacked directly. Whoever builds or distributes this image
# is responsible for reviewing and accepting https://developer.android.com/studio/terms themselves; if their policy
# requires recorded acceptance they must add it deliberately in a derived image.
#
# Not yet built here: this box has no container runtime (Docker/Podman deliberately not installed, Gate 2).
# TODO(when a runtime exists): pin the base image by digest and run the "container == native" APK hash comparison.
FROM debian:13-slim

ARG JDK_VERSION=21.0.13.1+2
ARG JDK_SHA256=bb8a93f9ae6e7a693b2b721e85dbeff26ae1a77447985a8d7afcdd9c7cf6222e
ARG GRADLE_VERSION=9.9.4
ARG GRADLE_SHA256=b2e9488498a2495d12f499d55c9a16fc48b1961ef051d384e13276e333de9f9b
ARG NDK_VERSION=29.0.14206865
ARG NDK_SHA256=4abbbcdc842f3d4879206e9695d52709603e52dd68d3c1fff04b3b5e7a308ecf
ARG CMAKE_VERSION=4.4.5
ARG CMAKE_SHA256=c18fde67bf408fe2c2e8f83f12d00c6936d4319d5a3bdde27f3c72152e3d0c90
ARG PLATFORM_SHA256=37607369a28c5b640b3a7998868d45898ebcb777565a0e85f9acf36f29631d2e
ARG BUILD_TOOLS_36_SHA256=5d9ac77fb6ff43d9da518a337b4fcf8f9097113df531d99ccefe80ef7ce8250b
ARG BUILD_TOOLS_37_SHA256=01af179347cbcd9c208b7f8171f7b21f6dd1d2f85bcd15e88caa51d5d7b86060
ARG PLATFORM_TOOLS_SHA256=214548146cadb2ca3508143d8a1d4be4c59de5bb837253e3ede89ed74cf450d1
ARG RUSTUP_INIT_SHA256=dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13
ARG RUST_VERSION=1.94.1
ARG XENIA_MIRI_TOOLCHAIN=nightly-2026-12-16
ARG CARGO_NDK_VERSION=4.1.2
ARG CARGO_AUDIT_VERSION=0.23.0
ARG GITLEAKS_SHA256=551f6fc83ea457d62a0d98237cbad105af8d557003051f41f3e7ca7b3f2470eb

LABEL org.opencontainers.image.title="xenia-fold7-build" \
      xenia.jdk="${JDK_VERSION}" xenia.gradle="${GRADLE_VERSION}" xenia.ndk="${NDK_VERSION}" \
      xenia.cmake="${CMAKE_VERSION}" xenia.rust="${RUST_VERSION}" xenia.miri="${XENIA_MIRI_TOOLCHAIN}" \
      xenia.cargo-ndk="${CARGO_NDK_VERSION}"

SHELL ["/bin/bash", "-euo", "pipefail", "-c"]
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl git make g++ python3 unzip xz-utils xxd zip \
 && rm -rf /var/lib/apt/lists/*

ENV XENIA_TOOLCHAINS=/workspace/toolchains
COPY scripts/ci/ /opt/xf7/ci/
RUN /opt/xf7/ci/provision-toolchains.sh --dest "$XENIA_TOOLCHAINS" --cache /tmp/xf7-dl \
 && rm -rf /tmp/xf7-dl "$XENIA_TOOLCHAINS/downloads" "$XENIA_TOOLCHAINS/rustup/downloads" "$XENIA_TOOLCHAINS/rustup/tmp" \
 && chmod -R a+rX "$XENIA_TOOLCHAINS"

# Non-interactive bash picks up the pinned environment automatically (same env.sh as the native box).
ENV BASH_ENV=/workspace/toolchains/env.sh
RUN useradd --create-home --uid 1000 builder && mkdir -p /workspace/src "$XENIA_TOOLCHAINS/gradle-home" \
 && chown -R builder:builder /workspace/src "$XENIA_TOOLCHAINS/gradle-home" "$XENIA_TOOLCHAINS/cargo" "$XENIA_TOOLCHAINS/rustup"
USER builder
WORKDIR /workspace/src
CMD ["bash", "-lc", "scripts/ci/ci-local.sh --check-toolchain"]
