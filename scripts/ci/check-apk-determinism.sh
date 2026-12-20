#!/usr/bin/env bash
# GATE-C10: two clean builds from the same commit in different directories must give a byte-identical UNSIGNED release APK.
# usage: check-apk-determinism.sh [repo-dir (default: this repo)] [apk path relative to repo root]
set -euo pipefail
# shellcheck source=_lib.sh
. "$(dirname "$(readlink -f "$0")")/_lib.sh"
repo="${1:-$REPO_ROOT}"
[ -f "$repo/settings.gradle.kts" ] || skip "no Gradle project at $repo yet"
ensure_toolchain_env
exec "$CI_DIR/repro_check.sh" "$repo" "${@:2}"
