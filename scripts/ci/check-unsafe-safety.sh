#!/usr/bin/env bash
# GATE-C8: (1) every crate root has #![deny(unsafe_op_in_unsafe_fn)] and #![warn(clippy::all, clippy::pedantic)];
#          (2) every 'unsafe { ... }' block has a '// SAFETY:' comment on the same or immediately preceding line;
#          (3) adpf_governor / input_mapper / xex_iso_reader have #![forbid(unsafe_code)] and no 'unsafe' at all.
set -euo pipefail
# shellcheck source=_lib.sh
. "$(dirname "$(readlink -f "$0")")/_lib.sh"
CRATES="$RUST_WS/crates"
[ -d "$CRATES" ] || skip "no $CRATES yet"
bad=0; n=0
for c in "$CRATES"/*/; do
  name=$(basename "$c"); root=""
  for r in "$c/src/lib.rs" "$c/src/main.rs"; do [ -f "$r" ] && root="$r" && break; done
  [ -n "$root" ] || continue
  n=$((n+1))
  grep -q '#!\[deny(unsafe_op_in_unsafe_fn)\]' "$root" || { echo "FAIL [C8] $name: missing #![deny(unsafe_op_in_unsafe_fn)]"; bad=$((bad+1)); }
  grep -Eq '#!\[warn\(clippy::all, *clippy::pedantic\)\]' "$root" || { echo "FAIL [C8] $name: missing #![warn(clippy::all, clippy::pedantic)]"; bad=$((bad+1)); }
  case "$name" in
    adpf_governor|input_mapper|xex_iso_reader)
      grep -q '#!\[forbid(unsafe_code)\]' "$root" || { echo "FAIL [C8] $name: missing #![forbid(unsafe_code)]"; bad=$((bad+1)); }
      if grep -rEn '(^|[^A-Za-z0-9_"/])unsafe([[:space:]]|$)' --include='*.rs' "$c/src" | grep -v 'forbid(unsafe_code)' | grep -vE '^[^:]+:[0-9]+:[[:space:]]*//' | grep -q .; then
        echo "FAIL [C8] $name: 'unsafe' used in a forbid(unsafe_code) crate"; bad=$((bad+1)); fi ;;
  esac
done
while IFS= read -r -d '' f; do
  out=$(awk '
    { line=$0; code=line; sub(/\/\/.*$/, "", code) }
    code ~ /(^|[^A-Za-z0-9_])unsafe[[:space:]]*\{/ {
      if (line !~ /\/\/ SAFETY:/ && prev !~ /^[[:space:]]*\/\/ SAFETY:/) printf "%s:%d: unsafe block without // SAFETY: comment\n", FILENAME, NR
    }
    { prev=line }' "$f")
  if [ -n "$out" ]; then echo "$out" | sed 's/^/FAIL [C8] /'; bad=$((bad+1)); fi
done < <(find "$CRATES" -type f -name '*.rs' -print0)
[ "$n" -gt 0 ] || skip "no crates with a lib.rs/main.rs yet"
[ "$bad" -eq 0 ] && echo "ok   [C8] $n crate root(s) + all unsafe blocks checked"
[ "$bad" -eq 0 ]
