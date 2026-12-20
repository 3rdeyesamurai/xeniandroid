#!/usr/bin/env bash
# provision-toolchains.sh — native (no Docker/Podman) provisioning of the pinned Xenia Fold 7 toolchain.
# Idempotent: re-running skips anything already installed at the pinned version.
#
#   scripts/ci/provision-toolchains.sh [--dest /workspace/toolchains] [--cache DIR]
#
# Everything is downloaded from the official upstream URL in toolchain-pins.env and SHA-256 verified
# before use. docker/Dockerfile.build installs the identical archives.
#
# ANDROID SDK LICENSES: this script does NOT run 'sdkmanager --licenses', does NOT write anything into
# <sdk>/licenses/, and does NOT use sdkmanager at all. It only verifies and unpacks the official archives.
# Accepting the Android SDK / NDK license terms is a human decision (see docker/Dockerfile.build header).
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DEST=/workspace/toolchains
CACHE=""
while [ $# -gt 0 ]; do
  case "$1" in
    --dest) DEST="$2"; shift 2 ;;
    --cache) CACHE="$2"; shift 2 ;;
    -h|--help) sed -n '2,14p' "$0"; exit 0 ;;
    *) echo "unknown arg: $1" >&2; exit 2 ;;
  esac
done
CACHE="${CACHE:-$DEST/downloads}"
# shellcheck source=toolchain-pins.env
. "$HERE/toolchain-pins.env"
mkdir -p "$DEST" "$CACHE"
SDK="$DEST/android-sdk"

log() { printf '\n==> %s\n' "$*"; }
fetch() { # url sha256 file
  local url="$1" sha="$2" f="$CACHE/$3"
  if [ -f "$f" ] && echo "$sha  $f" | sha256sum -c --status -; then return 0; fi
  log "download $3"; curl -fL --retry 3 -o "$f.part" "$url"; mv "$f.part" "$f"
  echo "$sha  $f" | sha256sum -c - >/dev/null || { echo "CHECKSUM MISMATCH: $3" >&2; rm -f "$f"; exit 1; }
}
sdk_install() { # relative-dest zip sha
  local rel="$1" zip="$2" sha="$3" dst tmp top
  dst="$SDK/$rel"
  [ -e "$dst" ] && { echo "have $rel"; return 0; }
  fetch "$ANDROID_REPO_URL/$zip" "$sha" "$zip"
  tmp="$(mktemp -d "$DEST/.unpack.XXXXXX")"; unzip -q "$CACHE/$zip" -d "$tmp"
  mkdir -p "$(dirname "$dst")"
  if [ "$(ls -A "$tmp" | wc -l)" = 1 ] && [ -d "$tmp/$(ls -A "$tmp")" ]; then top="$tmp/$(ls -A "$tmp")"; else top="$tmp"; fi
  mv "$top" "$dst"; rm -rf "$tmp"; echo "installed $rel"
}

# ---- JDK ----
if [ ! -x "$DEST/jdk-21/bin/java" ]; then
  fetch "$JDK_URL" "$JDK_SHA256" jdk21.tgz
  log "JDK $JDK_VERSION"; mkdir -p "$DEST/jdk-21"; tar -xzf "$CACHE/jdk21.tgz" -C "$DEST/jdk-21" --strip-components=1
fi
# ---- Gradle ----
if [ ! -x "$DEST/gradle-$GRADLE_VERSION/bin/gradle" ]; then
  fetch "$GRADLE_URL" "$GRADLE_SHA256" "gradle-$GRADLE_VERSION-bin.zip"
  log "Gradle $GRADLE_VERSION"; unzip -q "$CACHE/gradle-$GRADLE_VERSION-bin.zip" -d "$DEST"
fi
# ---- Android SDK (verified archives, no sdkmanager, no licenses written) ----
log "Android SDK"
sdk_install "platforms/android-$COMPILE_SDK" "$PLATFORM_ZIP" "$PLATFORM_SHA256"
sdk_install "build-tools/36.0.0" "$BUILD_TOOLS_36_ZIP" "$BUILD_TOOLS_36_SHA256"
sdk_install "build-tools/37.0.0" "$BUILD_TOOLS_37_ZIP" "$BUILD_TOOLS_37_SHA256"
sdk_install "cmake/$CMAKE_VERSION" "$CMAKE_ZIP" "$CMAKE_SHA256"
sdk_install "platform-tools" "$PLATFORM_TOOLS_ZIP" "$PLATFORM_TOOLS_SHA256"
sdk_install "ndk/$NDK_VERSION" "$NDK_ZIP" "$NDK_SHA256"
if [ "$(sha1sum "$CACHE/$NDK_ZIP" | cut -d' ' -f1)" != "$NDK_SHA1" ]; then echo "NDK SHA-1 mismatch" >&2; exit 1; fi
# ---- Rust ----
export RUSTUP_HOME="$DEST/rustup" CARGO_HOME="$DEST/cargo"
if [ ! -x "$CARGO_HOME/bin/rustup" ]; then
  fetch "$RUSTUP_INIT_URL" "$RUSTUP_INIT_SHA256" rustup-init; chmod +x "$CACHE/rustup-init"
  log "rustup + Rust $RUST_VERSION"
  RUSTUP_INIT_SKIP_PATH_CHECK=yes "$CACHE/rustup-init" -y --no-modify-path --profile minimal --default-toolchain "$RUST_VERSION" \
    --target "$RUST_TARGET" -c rustfmt -c clippy -c rust-src -c llvm-tools
fi
export PATH="$CARGO_HOME/bin:$PATH"
rustup toolchain list | grep -q "^$RUST_VERSION" || rustup toolchain install "$RUST_VERSION" --profile minimal -t "$RUST_TARGET" -c rustfmt -c clippy -c rust-src -c llvm-tools
rustup default "$RUST_VERSION"
rustup target add --toolchain "$RUST_VERSION" "$RUST_TARGET"
if ! rustup toolchain list | grep -q "^$XENIA_MIRI_TOOLCHAIN"; then
  log "Miri toolchain $XENIA_MIRI_TOOLCHAIN"
  rustup toolchain install "$XENIA_MIRI_TOOLCHAIN" --profile minimal -c miri -c rust-src
fi
if ! "$CARGO_HOME/bin/cargo-ndk" ndk --version 2>/dev/null | grep -q "$CARGO_NDK_VERSION"; then
  log "cargo-ndk $CARGO_NDK_VERSION"; cargo +"$RUST_VERSION" install cargo-ndk --version "$CARGO_NDK_VERSION" --locked
fi
# ---- GATE-C11 tools ----
if ! cargo-audit --version 2>/dev/null | grep -q "$CARGO_AUDIT_VERSION"; then
  log "cargo-audit $CARGO_AUDIT_VERSION"; cargo +"$RUST_VERSION" install cargo-audit --version "$CARGO_AUDIT_VERSION" --locked
fi
if ! "$CARGO_HOME/bin/gitleaks" version 2>/dev/null | grep -q "$GITLEAKS_VERSION"; then
  fetch "$GITLEAKS_URL" "$GITLEAKS_SHA256" gitleaks.tar.gz
  log "gitleaks $GITLEAKS_VERSION"; tar -xzf "$CACHE/gitleaks.tar.gz" -C "$CARGO_HOME/bin" gitleaks
fi
# ---- env.sh ----
install -m 0644 "$HERE/toolchain-env.sh" "$DEST/env.sh"
log "done. Use:  . $DEST/env.sh && scripts/ci/ci-local.sh --check-toolchain"
