#!/usr/bin/env bash
# GATE-C5: llvm-objdump --mattr=+all scan: zero SVE/SVE2/SME instructions and zero undecodable words.
# Thin wrapper over the single tested scripts/ci/apk_audit.py (CHECKS=C5).
# usage: check-zero-sve.sh <app.apk | directory-with-.so | lib.so>       (LEGACY_PACKAGING=0 to drop the DEFLATED-.so expectation)
set -euo pipefail
# shellcheck source=_lib.sh
. "$(dirname "$(readlink -f "$0")")/_lib.sh"
[ $# -ge 1 ] || { sed -n '2,4p' "$0" >&2; exit 2; }
ensure_toolchain_env
extra=(); [ "${LEGACY_PACKAGING:-1}" = 1 ] && extra=(--legacy-packaging)
CHECKS="${CHECKS:-C5}" exec python3 "$CI_DIR/apk_audit.py" "${extra[@]}" "$@"
