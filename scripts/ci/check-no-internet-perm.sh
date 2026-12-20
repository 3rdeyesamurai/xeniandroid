#!/usr/bin/env bash
# NFR-14 / FR-LIB-5: the merged AndroidManifest.xml inside the APK declares neither INTERNET nor MANAGE_EXTERNAL_STORAGE.
# usage: check-no-internet-perm.sh <app.apk>        (uses build-tools aapt2 'dump permissions')
set -euo pipefail
# shellcheck source=_lib.sh
. "$(dirname "$(readlink -f "$0")")/_lib.sh"
apk="${1:-}"; [ -n "$apk" ] || die "usage: $0 <app.apk>"; [ -f "$apk" ] || die "no such APK: $apk"
ensure_toolchain_env
command -v aapt2 >/dev/null || die "aapt2 not on PATH (source /workspace/toolchains/env.sh)"
perms=$(aapt2 dump permissions "$apk")
if echo "$perms" | grep -Eq "android\.permission\.(INTERNET|MANAGE_EXTERNAL_STORAGE)"; then
  echo "$perms" | grep -E "android\.permission\.(INTERNET|MANAGE_EXTERNAL_STORAGE)" | sed 's/^/FAIL [NFR-14] /'; exit 1
fi
echo "ok   [NFR-14] $apk: no INTERNET, no MANAGE_EXTERNAL_STORAGE ($(echo "$perms" | grep -c 'uses-permission' || true) uses-permission entries)"
