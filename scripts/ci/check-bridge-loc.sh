#!/usr/bin/env bash
# GATE-C7: every file under emulator-core/src/main/cpp/bridges/ must be strictly < 200 lines (wc -l < 200).
set -euo pipefail
# shellcheck source=_lib.sh
. "$(dirname "$(readlink -f "$0")")/_lib.sh"
[ -d "$BRIDGES_DIR" ] || skip "no $BRIDGES_DIR yet"
bad=0; n=0
while IFS= read -r -d '' f; do
  n=$((n+1)); lines=$(wc -l < "$f")
  if [ "$lines" -ge 200 ]; then echo "FAIL [C7] $f: $lines lines (must be < 200)"; bad=$((bad+1)); fi
done < <(find "$BRIDGES_DIR" -type f \( -name '*.cpp' -o -name '*.cc' -o -name '*.h' -o -name '*.hpp' \) -print0)
[ "$n" -gt 0 ] || skip "no bridge sources yet"
[ "$bad" -eq 0 ] && echo "ok   [C7] $n bridge file(s), all < 200 lines"
[ "$bad" -eq 0 ]
