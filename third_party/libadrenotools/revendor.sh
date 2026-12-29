#!/usr/bin/env bash
# revendor.sh — rebuild the vendored libadrenotools tree from its pins (ADR-0013 decision 1).
#
# usage: third_party/libadrenotools/revendor.sh [--check]
#   (no option)  clone both pins, copy FILES, apply patches/*.patch in name order (0001 and 0002 are upstream PRs,
#                0003 is this repository's memfd sealing / error-check patch), write the result over this directory.
#   --check      the same into a scratch directory, then fail if it differs from this directory in any way
#                (a changed, missing or extra file under include/, src/ or lib/).
# env:  ADRENOTOOLS_URL, LINKERNSBYPASS_URL   clone sources (default: GitHub). A local clone path works offline.
#       REVENDOR_ALLOW_OFFLINE=1              report an unfetchable pin as SKIP (exit 3) instead of failing.
# exit: 0 = done / identical, 1 = differs, a patch does not apply, or the pins could not be fetched,
#       3 = the pins could not be fetched and REVENDOR_ALLOW_OFFLINE=1 (SKIP).
set -euo pipefail

ADRENOTOOLS_URL="${ADRENOTOOLS_URL:-https://github.com/bylaws/libadrenotools.git}"
ADRENOTOOLS_COMMIT=8fae8ce254dfc1344527e05301e43f37dea2df80
LINKERNSBYPASS_URL="${LINKERNSBYPASS_URL:-https://github.com/bylaws/liblinkernsbypass.git}"
LINKERNSBYPASS_COMMIT=aa3975893d83ef1bc84c321ec60c65fbf1287887

# Paths relative to this directory. lib/linkernsbypass/* come from liblinkernsbypass, the rest from libadrenotools.
FILES="LICENSE
include/adrenotools/driver.h
include/adrenotools/priv.h
src/driver.cpp
src/hook/hook_impl.cpp
src/hook/hook_impl.h
src/hook/hook_impl_params.h
src/hook/kgsl.h
src/hook/main_hook.c
lib/linkernsbypass/LICENSE
lib/linkernsbypass/android_linker_ns.cpp
lib/linkernsbypass/android_linker_ns.h
lib/linkernsbypass/elf_soname_patcher.cpp
lib/linkernsbypass/elf_soname_patcher.h"

HERE="$(cd "$(dirname "$0")" && pwd)"
CHECK=0
case "${1:-}" in --check) CHECK=1 ;; "") ;; *) echo "usage: $0 [--check]" >&2; exit 2 ;; esac

WORK="$(mktemp -d)"; trap 'rm -rf "$WORK"' EXIT
fetch() { # url commit dir
  git -c core.autocrlf=false -c advice.detachedHead=false clone -q --no-checkout "$1" "$3" &&
    git -C "$3" -c core.autocrlf=false checkout -q "$2"
}
if ! fetch "$ADRENOTOOLS_URL" "$ADRENOTOOLS_COMMIT" "$WORK/lat" || ! fetch "$LINKERNSBYPASS_URL" "$LINKERNSBYPASS_COMMIT" "$WORK/lnb"; then
  if [ "${REVENDOR_ALLOW_OFFLINE:-}" = 1 ]; then
    echo "SKIP: could not fetch the libadrenotools pins (REVENDOR_ALLOW_OFFLINE=1)"
    exit 3
  fi
  echo "FAIL: could not fetch the libadrenotools pins (set ADRENOTOOLS_URL / LINKERNSBYPASS_URL to local clones, or REVENDOR_ALLOW_OFFLINE=1 to skip)"
  exit 1
fi
gitlink="$(git -C "$WORK/lat" ls-tree HEAD lib/linkernsbypass | awk '{print $3}')"
[ "$gitlink" = "$LINKERNSBYPASS_COMMIT" ] || { echo "FAIL: libadrenotools pins liblinkernsbypass at $gitlink, expected $LINKERNSBYPASS_COMMIT"; exit 1; }

OUT="$WORK/out"
while IFS= read -r f; do
  case "$f" in lib/linkernsbypass/*) src="$WORK/lnb/${f#lib/linkernsbypass/}" ;; *) src="$WORK/lat/$f" ;; esac
  mkdir -p "$OUT/$(dirname "$f")"; cp "$src" "$OUT/$f"
done <<<"$FILES"
for p in "$HERE"/patches/*.patch; do
  (cd "$OUT" && git apply --whitespace=nowarn "$p") || { echo "FAIL: $(basename "$p") does not apply to the pins"; exit 1; }
done

if [ "$CHECK" = 1 ]; then
  rc=0
  for d in LICENSE include src lib; do
    diff -r "$OUT/$d" "$HERE/$d" || rc=1
  done
  [ "$rc" = 0 ] && echo "ok: vendored libadrenotools equals pins + patches" || echo "FAIL: vendored libadrenotools differs from pins + patches (run $0 to regenerate)"
  exit "$rc"
fi
rm -rf "${HERE:?}/LICENSE" "${HERE:?}/include" "${HERE:?}/src" "${HERE:?}/lib"
cp -R "$OUT/." "$HERE/"
patches=("$HERE"/patches/*.patch)
echo "vendored libadrenotools $ADRENOTOOLS_COMMIT + liblinkernsbypass $LINKERNSBYPASS_COMMIT + ${#patches[@]} patch(es)"
