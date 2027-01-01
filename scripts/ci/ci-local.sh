#!/usr/bin/env bash
# ci-local.sh — single-command local gate runner for Xenia Fold 7 APK (AGENTS.md §6, GATE-C1..C11).
#
# usage: scripts/ci/ci-local.sh [mode] [options]
#   (no mode)            toolchain check + every gate whose inputs exist (C1..C9, C11, NFR-14, EC-2). Same as the AGENTS.md §6 gate.
#   --check-toolchain    ONLY verify the installed toolchain against scripts/ci/toolchain-pins.env (and Dockerfile drift).
#   --audit <apk|dir|so> ONLY run the binary audit (C4,C5,C6,APK) on that target; for an .apk also ADT, C9 + NFR-14.
#   --all                everything in default mode PLUS GATE-C10 (two clean release builds, byte-identical unsigned APK; slow).
#   --repro              ONLY GATE-C10.
#   --selftest           ONLY the audit self-test (synthetic positive/negative fixtures built with the pinned NDK).
#   --strict             a SKIPPED gate counts as failure (use for handoff once the Gradle/Rust projects exist; also CI=1).
#   --list               print the gate table and exit.
# Gate exit codes: 0 PASS, 3 SKIP (inputs not present yet; printed loudly), anything else FAIL.
# Overall exit: 0 only if there is no FAIL (and, with --strict, no SKIP).  2 = usage error.
# Native toolchain: sources /workspace/toolchains/env.sh when present (see scripts/ci/provision-toolchains.sh),
# otherwise expects the same pins on PATH (e.g. inside docker/Dockerfile.build).
# shellcheck disable=SC2317  # gate_* functions are invoked indirectly via gate()
set -uo pipefail
# shellcheck source=_lib.sh
. "$(dirname "$(readlink -f "$0")")/_lib.sh"
# shellcheck source=toolchain-pins.env
. "$CI_DIR/toolchain-pins.env"
ensure_toolchain_env
cd "$REPO_ROOT" || exit 2

MODE=default; STRICT=0; TARGET=""
[ -n "${CI:-}" ] && [ "${CI:-}" != 0 ] && [ "${CI:-}" != false ] && STRICT=1
while [ $# -gt 0 ]; do
  case "$1" in
    --check-toolchain) MODE=toolchain ;;
    --audit) MODE=audit; TARGET="${2:-}"; [ -n "$TARGET" ] || { echo "--audit needs a path" >&2; exit 2; }; shift ;;
    --all) MODE=all ;;
    --repro) MODE=repro ;;
    --selftest) MODE=selftest ;;
    --strict) STRICT=1 ;;
    --list) MODE=list ;;
    -h|--help) sed -n '2,19p' "$0"; exit 0 ;;
    *) echo "unknown option: $1 (see --help)" >&2; exit 2 ;;
  esac
  shift
done

LOGDIR="$(mktemp -d /tmp/xf7-ci.XXXXXX)"; trap 'rm -rf "$LOGDIR"' EXIT
RESULTS=(); NFAIL=0; NSKIP=0
record() { # id status detail
  RESULTS+=("$1|$2|$3"); [ "$2" = FAIL ] && NFAIL=$((NFAIL+1)); [ "$2" = SKIP ] && NSKIP=$((NSKIP+1)); true
}
gate() { # id description command...
  local id="$1" desc="$2"; shift 2
  printf '\n=== [%s] %s\n' "$id" "$desc"
  ( "$@" ) > "$LOGDIR/$id.log" 2>&1; local rc=$?
  tail -n 40 "$LOGDIR/$id.log"
  case $rc in 0) record "$id" PASS "$desc" ;; 3) record "$id" SKIP "$(grep -m1 '^SKIP' "$LOGDIR/$id.log" || echo "$desc")" ;; *) record "$id" FAIL "$desc (exit $rc)" ;; esac
}

# ---------------------------------------------------------------- toolchain check
TC_FAIL=0
tc_expect() { # label actual expected-substring
  if printf '%s' "$2" | grep -qF -- "$3"; then printf 'ok   %-26s %s\n' "$1" "$3"; else printf 'FAIL %-26s expected [%s] got [%s]\n' "$1" "$3" "$(printf '%s' "$2" | head -c 160)"; TC_FAIL=$((TC_FAIL+1)); fi
}
check_toolchain() {
  TC_FAIL=0
  echo "toolchain root: $XENIA_TOOLCHAINS   (pins: scripts/ci/toolchain-pins.env)"
  tc_expect "JDK" "$(java -version 2>&1)" "$JDK_VERSION"
  tc_expect "Gradle" "$(gradle --version 2>/dev/null)" "Gradle $GRADLE_VERSION"
  tc_expect "Android NDK" "$(grep Pkg.Revision "$ANDROID_NDK_ROOT/source.properties" 2>/dev/null)" "$NDK_VERSION"
  tc_expect "NDK ANDROID_NDK_HOME" "${ANDROID_NDK_HOME:-unset}" "ndk/$NDK_VERSION"
  tc_expect "CMake" "$(cmake --version 2>&1 | head -1)" "$CMAKE_VERSION"
  tc_expect "Ninja" "$(ninja --version 2>&1)" "$NINJA_VERSION"
  tc_expect "SDK platform" "$(ls "$ANDROID_HOME/platforms" 2>&1)" "android-$COMPILE_SDK"
  tc_expect "SDK build-tools 36" "$(ls "$ANDROID_HOME/build-tools" 2>&1)" "36.0.0"
  tc_expect "SDK build-tools 37" "$(ls "$ANDROID_HOME/build-tools" 2>&1)" "37.0.0"
  tc_expect "SDK platform-tools" "$(grep Pkg.Revision "$ANDROID_HOME/platform-tools/source.properties" 2>&1)" "37.0.3"
  tc_expect "zipalign (-P 16)" "$("$ANDROID_ZIPALIGN" -h 2>&1)" "-P"
  tc_expect "rustc" "$(rustc -vV 2>&1)" "release: $RUST_VERSION"
  tc_expect "rustc LLVM" "$(rustc -vV 2>&1)" "LLVM version: $RUST_LLVM_VERSION"
  tc_expect "rust target" "$(rustup target list --installed --toolchain "$RUST_VERSION" 2>&1)" "$RUST_TARGET"
  local comps; comps="$(rustup component list --installed --toolchain "$RUST_VERSION" 2>&1)"
  for c in rustfmt clippy rust-src llvm-tools; do tc_expect "rust component $c" "$comps" "$c"; done
  tc_expect "cargo-ndk" "$(cargo ndk --version 2>&1)" "$CARGO_NDK_VERSION"
  tc_expect "miri ($XENIA_MIRI_TOOLCHAIN)" "$(cargo +"$XENIA_MIRI_TOOLCHAIN" miri --version 2>&1)" "miri "
  tc_expect "cargo-audit" "$(cargo audit --version 2>&1)" "$CARGO_AUDIT_VERSION"
  tc_expect "gitleaks" "$(gitleaks version 2>&1)" "$GITLEAKS_VERSION"
  tc_expect "llvm-objdump (NDK)" "$(llvm-objdump --version 2>&1)" "LLVM version 21."
  tc_expect "llvm-readelf (NDK)" "$(llvm-readelf --version 2>&1)" "LLVM version 21."
  # Cross-Language ThinLTO needs the same LLVM major in rustc and NDK clang (ADR-0006).
  local rl nl
  rl="$(rustc -vV 2>/dev/null | sed -n 's/^LLVM version: \([0-9]*\)\..*/\1/p')"
  nl="$(llvm-objdump --version 2>/dev/null | sed -n 's/.*LLVM version \([0-9]*\)\..*/\1/p')"
  tc_expect "LLVM major rustc==NDK" "rustc=$rl ndk=$nl" "rustc=$nl ndk=$nl"
  for t in zip xz python3 unzip git; do command -v "$t" >/dev/null && printf 'ok   %-26s present\n' "host $t" || { echo "FAIL host $t missing"; TC_FAIL=$((TC_FAIL+1)); }; done
  # repo pins must agree with the pins file
  if [ -f rust-toolchain.toml ]; then
    tc_expect "rust-toolchain.toml" "$(cat rust-toolchain.toml)" "channel = \"$RUST_VERSION\""
    tc_expect "rust-toolchain targets" "$(cat rust-toolchain.toml)" "\"$RUST_TARGET\""
  else echo "FAIL rust-toolchain.toml missing"; TC_FAIL=$((TC_FAIL+1)); fi
  if [ -f docker/Dockerfile.build ]; then
    local k v
    for k in JDK_VERSION JDK_SHA256 GRADLE_VERSION GRADLE_SHA256 NDK_VERSION NDK_SHA256 CMAKE_VERSION CMAKE_SHA256 PLATFORM_SHA256 BUILD_TOOLS_36_SHA256 BUILD_TOOLS_37_SHA256 PLATFORM_TOOLS_SHA256 RUST_VERSION XENIA_MIRI_TOOLCHAIN CARGO_NDK_VERSION CARGO_AUDIT_VERSION GITLEAKS_SHA256 RUSTUP_INIT_SHA256; do
      v="$(eval "printf '%s' \"\$$k\"")"
      grep -Fxq "ARG $k=$v" docker/Dockerfile.build && printf 'ok   %-26s Dockerfile matches\n' "docker $k" || { echo "FAIL docker/Dockerfile.build: ARG $k != pins ($v)"; TC_FAIL=$((TC_FAIL+1)); }
    done
  else echo "FAIL docker/Dockerfile.build missing"; TC_FAIL=$((TC_FAIL+1)); fi
  if [ -d "$ANDROID_HOME/licenses" ]; then echo "info SDK licenses dir exists ($(ls "$ANDROID_HOME/licenses" | wc -l) file(s)); it was NOT created by these scripts"
  else echo "info SDK licenses dir absent: no Android SDK license has been accepted by tooling (archives unpacked directly)"; fi
  [ "$TC_FAIL" -eq 0 ]
}

# ---------------------------------------------------------------- gates
find_apk() { # variant -> path or empty
  ls "$REPO_ROOT"/app/build/outputs/apk/"$1"/*.apk 2>/dev/null | head -1
}
gate_gradle() {
  [ -x ./gradlew ] && [ -f settings.gradle.kts ] || skip "no Gradle project (gradlew + settings.gradle.kts) yet"
  ./gradlew --no-daemon --console=plain clean assembleDebug assembleRelease
}
rust_ws() { [ -f "$RUST_WS/Cargo.toml" ] || skip "no Cargo workspace at emulator-core/src/main/rust yet"; }
gate_fmt()    { rust_ws; cargo fmt --manifest-path "$RUST_WS/Cargo.toml" --all -- --check; }
gate_clippy() { rust_ws; cargo clippy --manifest-path "$RUST_WS/Cargo.toml" --workspace --all-targets -- -D warnings; }
gate_test()   { rust_ws; cargo test --manifest-path "$RUST_WS/Cargo.toml" --workspace --locked; }
gate_alloc_guard() { # assert_no_alloc around the per-frame hot paths (paper step 3)
  rust_ws
  cargo metadata --manifest-path "$RUST_WS/Cargo.toml" --no-deps --format-version 1 | grep -q '"alloc_guard":' \
    || skip "no crate declares the alloc_guard feature yet"
  cargo test --manifest-path "$RUST_WS/Cargo.toml" --workspace --locked --features alloc_guard
}
MIRI_CRATES="audio_pipeline telemetry_ring writewatch_tracker pipeline_cache_store input_mapper exception_bridge page_size:-Zmiri-tree-borrows gpu_mem_pool adpf_governor adpf_governor:-Zmiri-tree-borrows"
gate_miri() { # entries are crate[:MIRIFLAGS]
  rust_ws; local n=0 e c f
  for e in $MIRI_CRATES; do
    c="${e%%:*}"; f=""; [ "$c" = "$e" ] || f="${e#*:}"
    [ -d "$RUST_WS/crates/$c" ] || { echo "(crate $c not present yet)"; continue; }
    n=$((n+1)); echo "--- miri: $c${f:+ (MIRIFLAGS=$f)}"
    MIRIFLAGS="${MIRIFLAGS:-} $f" cargo +"$XENIA_MIRI_TOOLCHAIN" miri test --manifest-path "$RUST_WS/Cargo.toml" -p "$c" || return 1
  done
  [ "$n" -gt 0 ] || skip "no lock-free crates present yet"
}
gate_audit_apk() {
  local apk; apk="$(find_apk debug)"; [ -n "$apk" ] || skip "no debug APK built yet (app/build/outputs/apk/debug)"
  CHECKS=C4,C5,C6,APK,ADT,LIC python3 "$CI_DIR/apk_audit.py" --legacy-packaging "$apk"
}
ADT_DIR="$REPO_ROOT/third_party/libadrenotools"
gate_adt_src() { # EC-3 / ADR-0013 decision 1.2: the patched vendored sources map nothing W+X and run no constructor
  [ -d "$ADT_DIR" ] || skip "no third_party/libadrenotools yet"
  local hits
  hits=$(grep -rnE --include='*.c' --include='*.cc' --include='*.cpp' --include='*.h' --include='*.hpp' --include='*.s' --include='*.S' \
           'PROT_WRITE.*PROT_EXEC|PROT_EXEC.*PROT_WRITE|__attribute__ *\(\( *constructor' \
           "$ADT_DIR/include" "$ADT_DIR/src" "$ADT_DIR/lib" || true)
  local rc=0 f
  if [ -n "$hits" ]; then echo "$hits" | sed 's/^/FAIL [ADT] /'; rc=1; fi
  # AppSec M1 (heuristic, per file): a writable shared mapping must be unmapped, and a memfd must be
  # close-on-exec, sealable and sealed (F_SEAL_WRITE fails while such a mapping exists). Mappings of the
  # KGSL device fd are GPU memory handed to the caller, not a file the linker maps, and are not checked.
  while IFS= read -r f; do
    grep -q 'munmap(' "$f" || { echo "FAIL [ADT] $f: mmap PROT_WRITE + MAP_SHARED with no munmap"; rc=1; }
  done < <(grep -rnE --include='*.c' --include='*.cc' --include='*.cpp' 'mmap\(.*PROT_WRITE.*MAP_SHARED|mmap\(.*MAP_SHARED.*PROT_WRITE' \
             "$ADT_DIR/include" "$ADT_DIR/src" "$ADT_DIR/lib" | grep -v 'kgsl' | cut -d: -f1 | sort -u || true)
  hits=$(grep -rnE --include='*.c' --include='*.cc' --include='*.cpp' 'memfd_create *[(,]' "$ADT_DIR/include" "$ADT_DIR/src" "$ADT_DIR/lib" \
           | grep -vE 'MFD_CLOEXEC.*MFD_ALLOW_SEALING|MFD_ALLOW_SEALING.*MFD_CLOEXEC' || true)
  if [ -n "$hits" ]; then echo "$hits" | sed 's/^/FAIL [ADT] memfd without MFD_CLOEXEC|MFD_ALLOW_SEALING: /'; rc=1; fi
  while IFS= read -r f; do
    grep -q 'F_ADD_SEALS' "$f" || { echo "FAIL [ADT] $f: memfd_create with no F_ADD_SEALS"; rc=1; }
  done < <(grep -rlE --include='*.c' --include='*.cc' --include='*.cpp' 'memfd_create *[(,]' "$ADT_DIR/include" "$ADT_DIR/src" "$ADT_DIR/lib" || true)
  [ "$rc" = 0 ] && echo "ok   [ADT] no W+X, no constructor, shared writable mappings unmapped, memfds sealed (third_party/libadrenotools)"
  return "$rc"
}
gate_adt_revendor() { bash "$ADT_DIR/revendor.sh" --check; }   # unfetchable pins: FAIL, or SKIP (exit 3) with REVENDOR_ALLOW_OFFLINE=1
gate_release_apk() { # only release-intended APKs: a debug APK is debuggable by design
  local apk; apk="$(find_apk release)"; [ -n "$apk" ] || skip "no release APK built yet (app/build/outputs/apk/release)"
  CHECKS=REL python3 "$CI_DIR/apk_audit.py" "$apk"
}
gate_apk_c9()  { local apk; apk="$(find_apk debug)"; [ -n "$apk" ] || skip "no debug APK built yet"; "$CI_DIR/check-no-audiotrack.sh" "$apk"; }
gate_apk_n14() { local apk; apk="$(find_apk debug)"; [ -n "$apk" ] || skip "no debug APK built yet"; "$CI_DIR/check-no-internet-perm.sh" "$apk"; }
gate_c11() {
  local rc=0
  if [ -f "$RUST_WS/Cargo.lock" ]; then (cd "$RUST_WS" && cargo audit) || rc=1; else echo "(no Cargo.lock yet: cargo-audit skipped)"; fi
  gitleaks detect --source "$REPO_ROOT" --no-banner --redact --verbose || rc=1
  return "$rc"
}
audit_target() { # path
  local t="$1"
  case "$t" in *.apk) CHECKS=C4,C5,C6,APK,ADT,LIC python3 "$CI_DIR/apk_audit.py" --legacy-packaging "$t" && "$CI_DIR/check-no-audiotrack.sh" "$t" && "$CI_DIR/check-no-internet-perm.sh" "$t" ;;
               *) python3 "$CI_DIR/apk_audit.py" --legacy-packaging "$t" ;; esac
}

summary() {
  printf '\n================ ci-local summary ================\n'
  local r id st d
  for r in "${RESULTS[@]}"; do IFS='|' read -r id st d <<<"$r"; printf '%-6s %-5s %s\n' "$id" "$st" "$d"; done
  printf 'FAIL=%d SKIP=%d PASS=%d strict=%d\n' "$NFAIL" "$NSKIP" $((${#RESULTS[@]}-NFAIL-NSKIP)) "$STRICT"
  [ "$NSKIP" -gt 0 ] && echo "NOTE: $NSKIP gate(s) SKIPPED because their inputs do not exist yet; a green run with skips is NOT a full gate pass."
  if [ "$NFAIL" -gt 0 ]; then echo "RESULT: FAIL"; exit 1; fi
  if [ "$STRICT" = 1 ] && [ "$NSKIP" -gt 0 ]; then echo "RESULT: FAIL (--strict: skipped gates)"; exit 1; fi
  echo "RESULT: PASS"; exit 0
}

case "$MODE" in
  list)
    cat <<'EOF'
TOOL    toolchain pins (this script --check-toolchain)
C1      ./gradlew clean assembleDebug assembleRelease
C2      cargo fmt --check ; cargo clippy --workspace --all-targets -D warnings ; cargo test --workspace (also --features alloc_guard once it exists)
C3      cargo +$XENIA_MIRI_TOOLCHAIN miri test (audio_pipeline telemetry_ring writewatch_tracker pipeline_cache_store input_mapper exception_bridge page_size[-Zmiri-tree-borrows] gpu_mem_pool adpf_governor[default and -Zmiri-tree-borrows])
C4/C5/C6 apk_audit.py on the debug APK (16 KiB ELF, zero SVE/SVE2/SME, zero libvulkan DT_NEEDED) + wrappers check-*.sh
         and ADT (libadrenotools trio present + deflated, libmain_hook needs libhook_impl, no W+X PT_LOAD in any .so)
         and LIC (assets/licenses/THIRD_PARTY_NOTICES.md packaged, not empty)
ADTs    no PROT_WRITE with PROT_EXEC, no constructor, PROT_WRITE+MAP_SHARED mmap needs munmap, memfd needs
        MFD_CLOEXEC|MFD_ALLOW_SEALING and F_ADD_SEALS (third_party/libadrenotools sources, grep heuristic)
ADTv    third_party/libadrenotools/revendor.sh --check (pins + patches == vendored tree; unfetchable pins FAIL, SKIP only with REVENDOR_ALLOW_OFFLINE=1)
REL     apk_audit.py CHECKS=REL on the release APK (not debuggable, no __llvm_profile_*/__llvm_prf_* in any .so)
C7      check-bridge-loc.sh      C8 check-unsafe-safety.sh      EC-2 check-no-4kb-hardcode.sh
C9      check-no-audiotrack.sh   NFR-14 check-no-internet-perm.sh
C11     cargo audit + gitleaks
C10     check-apk-determinism.sh (--all / --repro only)
EOF
    exit 0 ;;
  toolchain) check_toolchain && echo "TOOLCHAIN OK" && exit 0; echo "TOOLCHAIN CHECK FAILED ($TC_FAIL)"; exit 1 ;;
  audit) audit_target "$TARGET"; exit $? ;;
  selftest) exec "$CI_DIR/audit-selftest.sh" ;;
  repro) exec "$CI_DIR/check-apk-determinism.sh" ;;
esac

gate TOOL "toolchain matches pins" check_toolchain
gate C1   "Gradle assembleDebug assembleRelease" gate_gradle
gate C2a  "cargo fmt --check" gate_fmt
gate C2b  "cargo clippy -D warnings" gate_clippy
gate C2c  "cargo test --workspace" gate_test
gate C2d  "cargo test --workspace --features alloc_guard" gate_alloc_guard
gate C3   "cargo miri test (lock-free crates)" gate_miri
gate C4-6 "APK audit: 16 KiB ELF / zero SVE / zero libvulkan / libadrenotools" gate_audit_apk
gate ADTs "libadrenotools sources: no W+X mapping, no constructor, memfd sealed" gate_adt_src
gate ADTv "libadrenotools re-vendor diff" gate_adt_revendor
gate REL  "release APK: not debuggable, no PGO instrumentation" gate_release_apk
gate C7   "C++ bridge files < 200 lines" "$CI_DIR/check-bridge-loc.sh"
gate C8   "unsafe policy + // SAFETY:" "$CI_DIR/check-unsafe-safety.sh"
gate EC-2 "no hardcoded 4 KiB" "$CI_DIR/check-no-4kb-hardcode.sh"
gate C9   "zero AudioTrack in dex" gate_apk_c9
gate N14  "no INTERNET / MANAGE_EXTERNAL_STORAGE" gate_apk_n14
gate C11  "cargo-audit + gitleaks" gate_c11
[ "$MODE" = all ] && gate C10 "reproducible unsigned release APK" "$CI_DIR/check-apk-determinism.sh"
summary
