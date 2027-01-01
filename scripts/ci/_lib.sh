# shellcheck shell=bash
# _lib.sh — shared helpers for scripts/ci/*.sh (source, do not execute).
# shellcheck disable=SC2034  # RUST_WS / BRIDGES_DIR are used by the scripts that source this file
# Exit-code convention for every gate script: 0 = PASS, 1 = FAIL, 2 = usage/tool error, 3 = SKIP (inputs do not exist yet).
CI_DIR="$(cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")" && pwd)"
REPO_ROOT="$(cd "$CI_DIR/../.." && pwd)"
RUST_WS="$REPO_ROOT/emulator-core/src/main/rust"
BRIDGES_DIR="$REPO_ROOT/emulator-core/src/main/cpp/bridges"
XENIA_TOOLCHAINS="${XENIA_TOOLCHAINS:-/workspace/toolchains}"

# Load the pinned native toolchain when it is installed (the build container has the pins on PATH instead).
# env.sh is idempotent. Do not test ANDROID_NDK_ROOT: GitHub runners preset it to their own unpinned NDK.
ensure_toolchain_env() {
  if [ -f "$XENIA_TOOLCHAINS/env.sh" ]; then
    # shellcheck disable=SC1091
    . "$XENIA_TOOLCHAINS/env.sh"
  fi
}
skip() { echo "SKIP: $*"; exit 3; }
die()  { echo "ERROR: $*" >&2; exit 2; }
