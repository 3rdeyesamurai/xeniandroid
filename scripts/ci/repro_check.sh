#!/usr/bin/env bash
# GATE-C10 / G-11 / OQ-8(a): two independent clean builds from the same commit, in DIFFERENT directories,
# must give a byte-identical UNSIGNED release APK.
# Wrapper: scripts/ci/check-apk-determinism.sh (GATE-C10). Forwarder: scripts/repro_check.sh.
# usage: repro_check.sh <git-repo-dir> [apk path relative to repo root]
# env:   GRADLE_CMD (default ./gradlew)   KEEP=1 keep workdirs
set -euo pipefail
# shellcheck source=_lib.sh
. "$(dirname "$(readlink -f "$0")")/_lib.sh"
ensure_toolchain_env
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
  echo "NOT REPRODUCIBLE - differing entries:"; python3 "$(dirname "$(readlink -f "$0")")/apk_diff.py" "$OUT/build1.apk" "$OUT/build2.apk" || true
  KEEP=1; exit 1
fi
