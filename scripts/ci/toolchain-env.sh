# shellcheck shell=sh
# toolchain-env.sh — source me:  . /workspace/toolchains/env.sh
# Installed to ${XENIA_TOOLCHAINS}/env.sh by scripts/ci/provision-toolchains.sh (this file is the source).
# POSIX sh / bash sourceable and idempotent (re-sourcing never duplicates PATH entries).
# Pins live in scripts/ci/toolchain-pins.env; the literal values below must match it
# (ci-local.sh --check-toolchain verifies the installed versions, not just this file).

XENIA_TOOLCHAINS="${XENIA_TOOLCHAINS:-/workspace/toolchains}"
export XENIA_TOOLCHAINS

export JAVA_HOME="$XENIA_TOOLCHAINS/jdk-21"
export ANDROID_HOME="$XENIA_TOOLCHAINS/android-sdk"
export ANDROID_SDK_ROOT="$ANDROID_HOME"
export ANDROID_NDK_ROOT="$ANDROID_HOME/ndk/29.0.14206865"
export ANDROID_NDK_HOME="$ANDROID_NDK_ROOT"
export ANDROID_ZIPALIGN="$ANDROID_HOME/build-tools/37.0.0/zipalign"
export RUSTUP_HOME="$XENIA_TOOLCHAINS/rustup"
export CARGO_HOME="$XENIA_TOOLCHAINS/cargo"
export GRADLE_USER_HOME="$XENIA_TOOLCHAINS/gradle-home"
export XENIA_MIRI_TOOLCHAIN="nightly-2026-12-16"
export XENIA_PINNED_RUST="1.94.1"

_xenia_path_prepend() {
  case ":$PATH:" in
    *":$1:"*) ;;
    *) [ -d "$1" ] && PATH="$1:$PATH" ;;
  esac
}
# Prepend in reverse priority order (last call = highest priority).
_xenia_path_prepend "$ANDROID_HOME/platform-tools"
_xenia_path_prepend "$ANDROID_HOME/build-tools/37.0.0"
_xenia_path_prepend "$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64/bin"
_xenia_path_prepend "$ANDROID_HOME/cmake/4.4.5/bin"
_xenia_path_prepend "$XENIA_TOOLCHAINS/gradle-9.9.4/bin"
_xenia_path_prepend "$JAVA_HOME/bin"
_xenia_path_prepend "$CARGO_HOME/bin"
unset -f _xenia_path_prepend
export PATH
