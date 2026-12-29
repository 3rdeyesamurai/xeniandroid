#!/usr/bin/env bash
# scripts/profiling/check-page-size.sh
#
# Prints the device kernel's page size (`adb shell getconf PAGE_SIZE`) and, when a page size is required, fails
# clearly if the device does not have it. Purpose: the runtime half of verification protocol step 1 — a 16 KiB
# run is only a 16 KiB run if the kernel reports 16384. The ELF half (PT_LOAD alignment) is GATE-C4,
# scripts/ci/check-elf-16kb.sh. Read-only; no root; no app needed. Documented in docs/ops/profiling.md.

set -euo pipefail

SCRIPT_NAME="${0##*/}"
# shellcheck source=scripts/profiling/_lib.sh
. "$(dirname "$(readlink -f "$0")")/_lib.sh"

expect=""

usage() {
  cat <<EOF
Usage: ${SCRIPT_NAME} [options]

Print the attached device's kernel page size; optionally require a specific one.

Options:
  -s, --serial <serial>   Target device (default: \$ANDROID_SERIAL, else the only attached device)
      --require-16k       Fail unless the kernel page size is 16384 (a 16 KiB run was requested)
      --expect <bytes>    Fail unless the kernel page size equals <bytes> (4096 or 16384)
  -h, --help              Show this help and exit

Exit status: 0 page size printed (and matched, if required), 1 bad usage, 2 adb/device failure,
             4 page size could not be read or does not match the requirement.

Examples:
  ${SCRIPT_NAME}
  ${SCRIPT_NAME} --require-16k
EOF
}

parse_args() {
  while [[ $# -gt 0 ]]; do
    case "$1" in
      -s|--serial)   need_value "$1" $#; serial="$2"; shift 2 ;;
      --require-16k) expect=16384; shift ;;
      --expect)      need_value "$1" $#; expect="$2"; shift 2 ;;
      -h|--help)     usage; exit 0 ;;
      *)             usage >&2; die 1 "unknown option: $1" ;;
    esac
  done
  if [[ -n "${expect}" && "${expect}" != "4096" && "${expect}" != "16384" ]]; then
    die 1 "--expect must be 4096 or 16384 (got: ${expect})"
  fi
}

main() {
  parse_args "$@"
  select_device

  local page kernel
  page="$(adb_sh 'getconf PAGE_SIZE')"
  # Older toybox builds only know the POSIX spelling.
  [[ "${page}" =~ ^[0-9]+$ ]] || page="$(adb_sh 'getconf PAGESIZE')"
  kernel="$(adb_sh 'uname -r')"
  [[ "${page}" =~ ^[0-9]+$ ]] || die 4 "could not read the page size from ${serial} (getconf returned: '${page}')"

  printf 'serial=%s\n' "${serial}"
  printf 'model=%s\n' "$(adb_sh 'getprop ro.product.model')"
  printf 'kernel=%s\n' "${kernel}"
  printf 'PAGE_SIZE=%s (%s KiB)\n' "${page}" "$((page / 1024))"

  if [[ -n "${expect}" && "${page}" != "${expect}" ]]; then
    if [[ "${expect}" == "16384" ]]; then
      die 4 "a 16 KiB run was requested but ${serial} runs a ${page}-byte-page kernel; this device cannot validate 16 KiB runtime behaviour (use a 16 KiB kernel: the Android 15+ developer option on supported devices, or a 16 KiB emulator image)"
    fi
    die 4 "page size ${expect} was required but ${serial} reports ${page}"
  fi
}

main "$@"
