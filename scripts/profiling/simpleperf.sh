#!/usr/bin/env bash
# scripts/profiling/simpleperf.sh
#
# CPU profile of the Xenia Fold 7 emulator threads with on-device simpleperf (DWARF call graphs), pulled and
# reported on the host with the NDK's simpleperf tools against the unstripped .so files of the build.
# Purpose: check that the untiling/swizzle and texture decode paths run vectorised NEON code (read the
# disassembly of the hot symbols) and where hardware cache misses land (verification protocol step 4).
#
# Requires: debuggable or profileable APK (or a userdebug device); no root. Hardware events
# (cache-misses, instructions) exist only if the device's PMU exposes them: `simpleperf list hw` is saved.
# Documented in docs/ops/profiling.md.

set -euo pipefail

SCRIPT_NAME="${0##*/}"
# shellcheck source=scripts/profiling/_lib.sh
. "$(dirname "$(readlink -f "$0")")/_lib.sh"

# Thread names as set by the host (host.cc set_name) and upstream: "Guest CPU <n>" is the observed guest
# processor thread name (docs/architecture/m4-verification.md). Check threads.txt in the run dir and adjust.
readonly DEFAULT_THREAD_RE='^(Guest CPU|GPU Commands|Emulator)'

package="${XF7_DEFAULT_PACKAGE}"
out_root="./xf7-profiling"
duration_s=10
freq=1000
events=""
thread_re="${DEFAULT_THREAD_RE}"
whole_process=0
symdir=""
ndk="${ANDROID_NDK_ROOT:-${ANDROID_NDK_HOME:-}}"
do_report=1

usage() {
  cat <<EOF
Usage: ${SCRIPT_NAME} [options] [--symdir <dir with unstripped .so>]

Record 'simpleperf record --call-graph dwarf' (equivalent to -g) on the app's emulator threads, pull
perf.data, and report it with the NDK's simpleperf against unstripped symbols.

Options:
  -s, --serial <serial>     Target device (default: \$ANDROID_SERIAL, else the only attached device)
  -p, --package <name>      Application id (default: ${XF7_DEFAULT_PACKAGE})
  -o, --output <dir>        Parent directory for the run (default: ${out_root})
  -d, --duration <seconds>  Recording length (default: ${duration_s})
  -f, --freq <hz>           Samples per second per thread (default: ${freq})
  -e, --events <list>       Comma-separated events, e.g. cpu-cycles,instructions,cache-misses (default: simpleperf's)
      --cache               Shorthand for -e cpu-cycles,instructions,cache-misses
  -t, --threads <regex>     Extended regex on thread names (/proc/<pid>/task/*/comm) to record
                            (default: '${DEFAULT_THREAD_RE}')
      --whole-process       Record every thread of the app instead of --threads
  -S, --symdir <dir>        Directory searched recursively for unstripped .so files (build output)
      --ndk <dir>           NDK root holding simpleperf/ (default: \$ANDROID_NDK_ROOT or \$ANDROID_NDK_HOME)
      --no-report           Record and pull only
  -h, --help                Show this help and exit

Exit status: 0 profile written, 1 bad usage, 2 adb/device/preflight/tool failure, 3 output dir error,
             4 capture failed.

Examples:
  ${SCRIPT_NAME} -d 15 --cache -S emulator-core/build
  ${SCRIPT_NAME} -t '^GPU Commands' -S app/build/intermediates/merged_native_libs --ndk /workspace/toolchains/ndk
EOF
}

parse_args() {
  while [[ $# -gt 0 ]]; do
    case "$1" in
      -s|--serial)     need_value "$1" $#; serial="$2"; shift 2 ;;
      -p|--package)    need_value "$1" $#; package="$2"; shift 2 ;;
      -o|--output)     need_value "$1" $#; out_root="$2"; shift 2 ;;
      -d|--duration)   need_value "$1" $#; duration_s="$2"; shift 2 ;;
      -f|--freq)       need_value "$1" $#; freq="$2"; shift 2 ;;
      -e|--events)     need_value "$1" $#; events="$2"; shift 2 ;;
      --cache)         events="cpu-cycles,instructions,cache-misses"; shift ;;
      -t|--threads)    need_value "$1" $#; thread_re="$2"; shift 2 ;;
      --whole-process) whole_process=1; shift ;;
      -S|--symdir)     need_value "$1" $#; symdir="$2"; shift 2 ;;
      --ndk)           need_value "$1" $#; ndk="$2"; shift 2 ;;
      --no-report)     do_report=0; shift ;;
      -h|--help)       usage; exit 0 ;;
      *)               usage >&2; die 1 "unknown option: $1" ;;
    esac
  done
  validate_package "${package}"
  validate_uint --duration "${duration_s}"
  validate_uint --freq "${freq}"
  [[ "${duration_s}" -ge 1 ]] || die 1 "--duration must be at least 1 second"
  [[ "${freq}" -ge 1 ]] || die 1 "--freq must be at least 1"
  if [[ -n "${events}" && ! "${events}" =~ ^[A-Za-z0-9_:.-]+(,[A-Za-z0-9_:.-]+)*$ ]]; then
    die 1 "invalid --events list: ${events}"
  fi
  # The regex is applied by awk in select_threads; let awk reject a malformed one up front.
  awk -v re="${thread_re}" 'BEGIN { if ("" ~ re) {} }' 2>/dev/null || die 1 "invalid --threads regex: ${thread_re}"
  if [[ "${do_report}" -eq 1 && -n "${symdir}" && ! -d "${symdir}" ]]; then
    die 1 "--symdir ${symdir} is not a directory"
  fi
}

# Host-side NDK pieces; resolved before recording so a missing NDK fails fast.
host_simpleperf=""
resolve_ndk() {
  if [[ -z "${ndk}" && -f "${XENIA_TOOLCHAINS:-/workspace/toolchains}/env.sh" ]]; then
    # shellcheck disable=SC1091
    . "${XENIA_TOOLCHAINS:-/workspace/toolchains}/env.sh"
    ndk="${ANDROID_NDK_ROOT:-${ANDROID_NDK_HOME:-}}"
  fi
  [[ -n "${ndk}" && -d "${ndk}/simpleperf" ]] \
    || die 2 "NDK simpleperf not found (pass --ndk <ndk root> or set ANDROID_NDK_ROOT; or use --no-report)"
  local host_dir
  case "$(uname -s)-$(uname -m)" in
    Linux-x86_64)  host_dir="linux/x86_64" ;;
    Darwin-*)      host_dir="darwin/x86_64" ;;
    *)             die 2 "no NDK simpleperf host binary for $(uname -s)-$(uname -m)" ;;
  esac
  host_simpleperf="${ndk}/simpleperf/bin/${host_dir}/simpleperf"
  [[ -x "${host_simpleperf}" ]] \
    || die 2 "${host_simpleperf} is missing or not executable (a Windows NDK has no Linux binary: use a Linux NDK under WSL)"
  command -v python3 >/dev/null 2>&1 || die 2 "python3 is required for the NDK simpleperf scripts"
}

select_threads() { # select_threads <pid> <run dir>: prints comma-separated tids
  local pid="$1" dir="$2"
  # Readable by the shell user (readproc group); pid is validated as decimal by app_pid.
  adb_sh "for t in /proc/${pid}/task/*; do printf '%s\t%s\n' \"\${t##*/}\" \"\$(cat \"\$t/comm\" 2>/dev/null)\"; done" \
    > "${dir}/threads.txt"
  [[ -s "${dir}/threads.txt" ]] || die 4 "could not list threads of pid ${pid}"
  local tids
  tids="$(awk -F'\t' -v re="${thread_re}" '$2 ~ re && $1 ~ /^[0-9]+$/ { printf "%s%s", sep, $1; sep="," }' \
    "${dir}/threads.txt")"
  if [[ -z "${tids}" ]]; then
    printf 'threads of %s (tid<TAB>name):\n' "${package}" >&2
    cut -f2 "${dir}/threads.txt" | sort | uniq -c | sort -rn >&2
    die 2 "no thread name matches --threads '${thread_re}' (pick from the list above, or use --whole-process)"
  fi
  printf '%s' "${tids}"
}

report() { # report <run dir>
  local dir="$1" scripts="${ndk}/simpleperf"
  if [[ -n "${symdir}" ]]; then
    log "building binary_cache from ${symdir} (unstripped libraries matched by build id)"
    if ! (cd "${dir}" && python3 "${scripts}/binary_cache_builder.py" -i perf.data -lib "$(readlink -f "${symdir}")" \
          > binary_cache_builder.log 2>&1); then
      warn "binary_cache_builder.py failed (see ${dir}/binary_cache_builder.log); reporting without host symbols"
    fi
  else
    warn "no --symdir: app .so symbols come from the stripped on-device copies only"
  fi
  local -a symfs=()
  if [[ -d "${dir}/binary_cache" ]]; then symfs=(--symfs "${dir}/binary_cache"); fi

  log "text reports"
  "${host_simpleperf}" report -i "${dir}/perf.data" "${symfs[@]+"${symfs[@]}"}" \
    --sort comm,dso,symbol --percent-limit 0.5 > "${dir}/report-symbols.txt" 2> "${dir}/report.stderr" \
    || warn "simpleperf report failed (see ${dir}/report.stderr)"
  "${host_simpleperf}" report -i "${dir}/perf.data" "${symfs[@]+"${symfs[@]}"}" \
    --sort dso,symbol -g --percent-limit 2 > "${dir}/report-callgraph.txt" 2>> "${dir}/report.stderr" \
    || warn "simpleperf call-graph report failed (see ${dir}/report.stderr)"

  log "HTML report with disassembly of the app libraries (NEON check)"
  if ! (cd "${dir}" && python3 "${scripts}/report_html.py" -i perf.data -o report.html --add_disassembly \
        --binary_filter libxenia_android_core.so --no_browser > report_html.log 2>&1); then
    warn "report_html.py failed (see ${dir}/report_html.log)"
  fi
}

main() {
  parse_args "$@"
  select_device
  if [[ "${do_report}" -eq 1 ]]; then resolve_ndk; fi
  require_sdk 29 "simpleperf profiling of a profileable app"
  require_installed "${package}"
  require_profileable "${package}"
  [[ -n "$(adb_sh 'command -v simpleperf')" ]] || die 2 "simpleperf is not on the device's PATH (/system/bin/simpleperf)"

  local pid
  pid="$(app_pid "${package}")"
  [[ -n "${pid}" ]] || die 2 "${package} is not running: launch it and the scene to profile first"

  local dir
  dir="$(make_run_dir "${out_root}" xf7-simpleperf)"
  write_device_facts "${dir}/device.txt"
  adb_sh 'simpleperf list hw' > "${dir}/simpleperf-list-hw.txt"
  log "run directory: ${dir}"

  local -a target=(--app "${package}")
  if [[ "${whole_process}" -eq 0 ]]; then
    local tids
    tids="$(select_threads "${pid}" "${dir}")"
    target+=(-t "${tids}")
    log "recording threads ${tids} (see threads.txt)"
  else
    log "recording every thread of pid ${pid}"
  fi

  local dev_data
  dev_data="/data/local/tmp/xf7-perf-$(utc_stamp).data"
  local -a rec=(simpleperf record "${target[@]}" --call-graph dwarf -f "${freq}" --duration "${duration_s}" -o "${dev_data}")
  if [[ -n "${events}" ]]; then rec+=(-e "${events}"); fi
  printf '%s\n' "${rec[*]}" > "${dir}/record-command.txt"
  log "${rec[*]}"

  local rc=0
  "${adb_cmd[@]}" shell "${rec[@]}" 2>&1 | tr -d '\r' | tee "${dir}/record.log" || rc=$?
  local pull_rc=0
  "${adb_cmd[@]}" pull "${dev_data}" "${dir}/perf.data" >> "${dir}/record.log" 2>&1 || pull_rc=$?
  "${adb_cmd[@]}" shell rm -f "${dev_data}" >/dev/null 2>&1 || true
  [[ "${rc}" -eq 0 ]] || die 4 "simpleperf record failed (see ${dir}/record.log)"
  [[ "${pull_rc}" -eq 0 && -s "${dir}/perf.data" ]] || die 4 "perf.data pull failed or empty (see ${dir}/record.log)"
  log "perf.data: ${dir}/perf.data"

  if [[ "${do_report}" -eq 1 ]]; then report "${dir}"; fi
  log "done; read report-symbols.txt first, then report.html (docs/ops/profiling.md)"
}

main "$@"
