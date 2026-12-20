#!/usr/bin/env bash
# GATE-C9: zero 'AudioTrack' references in the APK's classes*.dex (all audio goes through native AAudio/Oboe).
# usage: check-no-audiotrack.sh <app.apk>
set -euo pipefail
# shellcheck source=_lib.sh
. "$(dirname "$(readlink -f "$0")")/_lib.sh"
apk="${1:-}"; [ -n "$apk" ] || die "usage: $0 <app.apk>"; [ -f "$apk" ] || die "no such APK: $apk"
total=0; dexes=0
for d in $(unzip -Z1 "$apk" | grep -E '^classes[0-9]*\.dex$' || true); do
  dexes=$((dexes+1)); c=$(unzip -p "$apk" "$d" | grep -a -c 'AudioTrack' || true); total=$((total+c))
done
[ "$dexes" -gt 0 ] || die "no classes*.dex in $apk"
if [ "$total" -ne 0 ]; then echo "FAIL [C9] $apk: $total dex line(s) reference AudioTrack"; exit 1; fi
echo "ok   [C9] $apk: $dexes dex file(s), 0 AudioTrack references"
