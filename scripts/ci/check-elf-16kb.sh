#!/usr/bin/env bash
# GATE-C4: every PT_LOAD p_align is a multiple of 0x4000 on all shipped arm64 .so (+ APK ABI/packaging/zipalign).
# Thin wrapper over the single tested scripts/ci/apk_audit.py (CHECKS=C4,APK).
# usage: check-elf-16kb.sh <app.apk | directory-with-.so | lib.so>       (LEGACY_PACKAGING=0 to drop the DEFLATED-.so expectation)
set -euo pipefail
# shellcheck source=_lib.sh
. "$(dirname "$(readlink -f "$0")")/_lib.sh"
[ $# -ge 1 ] || { sed -n '2,4p' "$0" >&2; exit 2; }
ensure_toolchain_env
extra=(); [ "${LEGACY_PACKAGING:-1}" = 1 ] && extra=(--legacy-packaging)
CHECKS="${CHECKS:-C4,APK}" exec python3 "$CI_DIR/apk_audit.py" "${extra[@]}" "$@"
