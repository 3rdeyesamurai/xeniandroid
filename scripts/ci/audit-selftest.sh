#!/usr/bin/env bash
# audit-selftest.sh — proves the CI audits can actually FAIL. Builds synthetic fixtures (no copyrighted content)
# with the pinned NDK r29 clang and asserts apk_audit.py / the check-*.sh wrappers give the expected verdicts.
# Positive controls must pass; negative controls (4 KiB align, SVE, SME, direct libvulkan, STORED unaligned .so,
# INTERNET permission, AudioTrack string) must be rejected. Exit 0 only if every expectation holds.
set -uo pipefail
# shellcheck source=_lib.sh
. "$(dirname "$(readlink -f "$0")")/_lib.sh"
ensure_toolchain_env
[ -n "${ANDROID_NDK_ROOT:-}" ] || die "ANDROID_NDK_ROOT not set"
BIN="$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64/bin"
CC="$BIN/aarch64-linux-android35-clang"
W="$(mktemp -d /tmp/xf7-selftest.XXXXXX)"; trap 'rm -rf "$W"' EXIT
mkdir -p "$W/libs"; cd "$W" || exit 2
FAILS=0; N=0
expect() { # label want(0|1) cmd...
  local label="$1" want="$2"; shift 2; N=$((N+1))
  "$@" > "$W/out.txt" 2>&1; local rc=$?
  if [ "$rc" -eq "$want" ]; then printf 'ok   %-48s (exit %d as expected)\n' "$label" "$rc"
  else printf 'FAIL %-48s want exit %s got %d\n' "$label" "$want" "$rc"; sed 's/^/     | /' "$W/out.txt" | tail -8; FAILS=$((FAILS+1)); fi
}

cat > neon.c <<'EOF'
#include <arm_neon.h>
#include <stddef.h>
int z0_symbol_neon(const int32_t*a,const int32_t*b,int32_t*o,size_t n){ /* symbol names that look like SVE regs */
  for(size_t i=0;i+4<=n;i+=4){ int32x4_t x=vld1q_s32(a+i), y=vld1q_s32(b+i); vst1q_s32(o+i, vmlaq_s32(x,y,y)); }
  return (int)n; }
int p0_dot(const int8_t*a,const int8_t*b){ int32x4_t acc=vdupq_n_s32(0); acc=vdotq_s32(acc,vld1q_s8(a),vld1q_s8(b)); return vaddvq_s32(acc);}
unsigned cnt_neon(unsigned long long x){ return vaddv_u8(vcnt_u8(vcreate_u8(x))); }
EOF
cat > sve.c <<'EOF'
#include <arm_sve.h>
#include <stdint.h>
void sve_add(const int32_t*a,const int32_t*b,int32_t*o,int64_t n){
  for(int64_t i=0;i<n;i+=svcntw()){ svbool_t pg=svwhilelt_b32(i,n); svst1(pg,o+i,svadd_z(pg,svld1(pg,a+i),svld1(pg,b+i))); } }
EOF
cat > sve_scalar.S <<'EOF'
.text
.arch armv9-a+sve2+sme
.global f
f: rdvl x0, #1
   cntd x1
   addvl sp, sp, #-1
   ret
EOF
cat > sme.S <<'EOF'
.text
.arch armv9-a+sme
.global g
g: smstart
   smstop
   ret
EOF
echo 'void* f(void){ extern void* dlopen(const char*,int); return dlopen("libvulkan.so", 2); }' > vk_dlopen.c
printf '#include <vulkan/vulkan.h>\nvoid* f(void){ return (void*)vkGetInstanceProcAddr; }\n' > vk_needed.c

mk() { "$CC" -shared -fPIC -O2 "$@"; }
mk neon.c -march=armv8.7-a+crc+dotprod+fp16+lse -Wl,-z,max-page-size=16384 -o libs/libgood_neon.so || die "fixture build failed (neon)"
mk neon.c -march=armv8.7-a+crc+dotprod+fp16+lse -Wl,-z,max-page-size=4096 -Wl,-z,common-page-size=4096 -o libs/libbad_4k.so || die "fixture build failed (4k)"
mk sve.c -march=armv9-a+sve2 -o libs/libbad_sve.so || die "fixture build failed (sve)"
mk sve_scalar.S -o libs/libbad_sve_asm.so || die "fixture build failed (sve asm)"
mk sme.S -o libs/libbad_sme.so || die "fixture build failed (sme)"
mk vk_dlopen.c -ldl -o libs/libgood_vk_dlopen.so || die "fixture build failed (vk dlopen)"
mk vk_needed.c -lvulkan -o libs/libbad_vk_needed.so || die "fixture build failed (vk needed)"

A="python3 $CI_DIR/apk_audit.py"
expect "C4/C5/C6 good NEON lib passes"          0 $A libs/libgood_neon.so
expect "C6 dlopen('libvulkan.so') is NOT linkage" 0 env CHECKS=C6 $A libs/libgood_vk_dlopen.so
expect "C4 4 KiB-aligned lib rejected"          1 env CHECKS=C4 $A libs/libbad_4k.so
expect "C5 SVE2 C code rejected"                1 env CHECKS=C5 $A libs/libbad_sve.so
expect "C5 SVE asm (rdvl/cntd/addvl) rejected"  1 env CHECKS=C5 $A libs/libbad_sve_asm.so
expect "C5 SME (smstart/smstop) rejected"       1 env CHECKS=C5 $A libs/libbad_sme.so
expect "C6 direct libvulkan DT_NEEDED rejected" 1 env CHECKS=C6 $A libs/libbad_vk_needed.so
expect "C5 NEON-only lib not flagged by C4/C6"  0 env CHECKS=C4,C6 $A libs/libgood_neon.so
expect "wrapper check-elf-16kb.sh (good)"       0 "$CI_DIR/check-elf-16kb.sh" libs/libgood_neon.so
expect "wrapper check-elf-16kb.sh (bad)"        1 "$CI_DIR/check-elf-16kb.sh" libs/libbad_4k.so
expect "wrapper check-zero-sve.sh (good)"       0 "$CI_DIR/check-zero-sve.sh" libs/libgood_neon.so
expect "wrapper check-zero-sve.sh (bad)"        1 "$CI_DIR/check-zero-sve.sh" libs/libbad_sve.so
expect "wrapper check-no-libvulkan.sh (good)"   0 "$CI_DIR/check-no-libvulkan.sh" libs/libgood_vk_dlopen.so
expect "wrapper check-no-libvulkan.sh (bad)"    1 "$CI_DIR/check-no-libvulkan.sh" libs/libbad_vk_needed.so
expect "usage error is exit 2, not 1"           2 python3 "$CI_DIR/apk_audit.py"

# APK-level packaging (legacy packaging = DEFLATED .so; STORED + unaligned must fail)
python3 - <<'PY'
import zipfile
def mk(out, lib, stored):
    z = zipfile.ZipFile(out, 'w', compression=zipfile.ZIP_DEFLATED)
    z.writestr('AndroidManifest.xml', b'x' * 37)          # odd size: shifts the .so data offset off 16 KiB
    zi = zipfile.ZipInfo('lib/arm64-v8a/libgood_neon.so', (1981, 1, 1, 0, 0, 0))
    zi.compress_type = zipfile.ZIP_STORED if stored else zipfile.ZIP_DEFLATED
    z.writestr(zi, open(lib, 'rb').read()); z.close()
mk('deflated.apk', 'libs/libgood_neon.so', False)
mk('stored_unaligned.apk', 'libs/libgood_neon.so', True)
z = zipfile.ZipFile('wrong_abi.apk', 'w'); z.writestr('lib/armeabi-v7a/libx.so', open('libs/libgood_neon.so', 'rb').read()); z.close()
for name, body in (('notices.apk', b'# Third-party notices\n'), ('notices_empty.apk', b'')):
    z = zipfile.ZipFile(name, 'w', compression=zipfile.ZIP_DEFLATED)
    z.writestr('lib/arm64-v8a/libgood_neon.so', open('libs/libgood_neon.so', 'rb').read())
    z.writestr('assets/licenses/THIRD_PARTY_NOTICES.md', body); z.close()
PY
expect "APK deflated legacy packaging passes"   0 $A --legacy-packaging deflated.apk
expect "APK STORED unaligned .so rejected"      1 $A --legacy-packaging stored_unaligned.apk
expect "APK non-arm64 ABI rejected"             1 env CHECKS=APK $A wrong_abi.apk
expect "LIC licence notices asset passes"       0 env CHECKS=LIC $A notices.apk
expect "LIC missing notices asset rejected"     1 env CHECKS=LIC $A deflated.apk
expect "LIC empty notices asset rejected"       1 env CHECKS=LIC $A notices_empty.apk

# Permission / AudioTrack gates using aapt2-linked and hand-made APKs
JAR="$ANDROID_HOME/platforms/android-36/android.jar"
if command -v aapt2 >/dev/null && [ -f "$JAR" ]; then
  mkperm() { printf '<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="x.t"><application/>%s</manifest>' "$2" > m.xml
             aapt2 link -o "$1" --manifest m.xml -I "$JAR" --min-sdk-version 35 --target-sdk-version 36 >/dev/null; }
  mkperm clean.apk ''
  mkperm inet.apk '<uses-permission android:name="android.permission.INTERNET"/>'
  mkperm mext.apk '<uses-permission android:name="android.permission.MANAGE_EXTERNAL_STORAGE"/>'
  expect "NFR-14 clean manifest passes"           0 "$CI_DIR/check-no-internet-perm.sh" clean.apk
  expect "NFR-14 INTERNET rejected"               1 "$CI_DIR/check-no-internet-perm.sh" inet.apk
  expect "NFR-14 MANAGE_EXTERNAL_STORAGE rejected" 1 "$CI_DIR/check-no-internet-perm.sh" mext.apk
else echo "WARN aapt2/android.jar missing: NFR-14 tests not run"; FAILS=$((FAILS+1)); fi
python3 - <<'PY'
import zipfile
for name, body in (('dex_clean.apk', b'dex\n035\0Landroid/media/AAudio;\0'),
                  ('dex_audiotrack.apk', b'dex\n035\0Landroid/media/AudioTrack;\0'),
                  # regression: Compose Key.MediaAudioTrack contains 'AudioTrack' but is not android.media.AudioTrack
                  ('dex_mediaaudiotrack.apk', b'dex\n035\0Landroidx/compose/ui/input/key/Key;\0MediaAudioTrack\0'
                                              b'access$getMediaAudioTrack$cp\0getMediaAudioTrack-EK5gGoQ\0'),
                  ('dex_audiotrack_nested.apk', b'dex\n035\0Landroid/media/AudioTrack$Builder;\0'),
                  ('dex_audiotrack_dotted.apk', b'dex\n035\0android.media.AudioTrack\0')):
    z = zipfile.ZipFile(name, 'w'); z.writestr('classes.dex', body); z.close()
PY
expect "C9 dex without AudioTrack passes"       0 "$CI_DIR/check-no-audiotrack.sh" dex_clean.apk
expect "C9 dex with AudioTrack rejected"        1 "$CI_DIR/check-no-audiotrack.sh" dex_audiotrack.apk
expect "C9 dex with Compose MediaAudioTrack passes" 0 "$CI_DIR/check-no-audiotrack.sh" dex_mediaaudiotrack.apk
expect "C9 dex with AudioTrack\$Builder rejected" 1 "$CI_DIR/check-no-audiotrack.sh" dex_audiotrack_nested.apk
expect "C9 dex with dotted android.media.AudioTrack rejected" 1 "$CI_DIR/check-no-audiotrack.sh" dex_audiotrack_dotted.apk

echo; echo "selftest: $((N)) expectations, $FAILS failure(s)"
[ "$FAILS" -eq 0 ]
