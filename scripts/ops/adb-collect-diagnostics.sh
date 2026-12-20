#!/usr/bin/env bash
# scripts/ops/adb-collect-diagnostics.sh
#
# Collects a timestamped, self-describing diagnostics bundle from a physical Galaxy Z Fold 7 running the
# Xenia Fold 7 APK (applicationId com.xenia.fold7). Read-only on the device except for the optional
# --clear-logcat mode. It only records what the device returned; it never decides pass/fail.
#
# Bundle layout (<outdir>/xf7-diag-<serial>-<UTC timestamp>/):
#   SUMMARY.txt            what was captured, what failed, key device facts
#   device/                getprop dump + key properties, getconf PAGESIZE, ABI list, GPU/Vulkan props
#   logcat/                full dump, filtered views (xenia|adreno|vulkan|avc|...), avc denials, crash buffer
#   dumpsys/               thermalservice, meminfo/gfxinfo/package for the app, input, device_state, dropbox crashes
#   app/                   pid, /proc/<pid>/maps excerpt and driver files (debuggable builds only, via run-as)
#   diagnostics/           pulled xenia-diagnostics-*.zip exports (Thermal > Native runtime > Export diagnostics ZIP)
#
# Documented in docs/operations/fold7-sideload-verification.md and docs/operations/telemetry-observability-runbook.md.

set -euo pipefail

readonly DEFAULT_PACKAGE="com.xenia.fold7"
readonly SCRIPT_NAME="${0##*/}"

package="${DEFAULT_PACKAGE}"
out_root="./xf7-diagnostics"
serial="${ANDROID_SERIAL:-}"
do_pull=1
do_tar=0
clear_only=0
warnings=0
summary=""
bundle=""
stamp=""
app_pid=""
pulled_count=0
adb_cmd=(adb)

usage() {
  cat <<EOF
Usage: ${SCRIPT_NAME} [options]

Collect a Galaxy Z Fold 7 diagnostics bundle over ADB into a timestamped local directory.

Options:
  -s, --serial <serial>   Target device serial (default: \$ANDROID_SERIAL, else the only attached device)
  -o, --output <dir>      Parent directory for the bundle (default: ${out_root})
  -p, --package <name>    Application id to inspect (default: ${DEFAULT_PACKAGE})
  -n, --no-pull           Do not pull exported diagnostics ZIPs
  -z, --tar               Also write <bundle>.tar.gz next to the bundle directory
  -C, --clear-logcat      Clear all logcat buffers on the device and exit (run before a test pass)
  -h, --help              Show this help and exit

Exit status: 0 bundle written (see SUMMARY.txt for optional captures that failed),
             1 bad usage, 2 adb missing / no usable device, 3 bundle directory could not be created.

Examples:
  ${SCRIPT_NAME} --clear-logcat
  ${SCRIPT_NAME} -s R5CXXXXXXXX -o ~/xf7-evidence --tar
EOF
}

die() { # die <exit-code> <message...>
  local code="$1"; shift
  printf 'error: %s\n' "$*" >&2
  exit "${code}"
}

log() { printf '[%s] %s\n' "${SCRIPT_NAME}" "$*"; }

warn() {
  warnings=$((warnings + 1))
  printf '[%s] warning: %s\n' "${SCRIPT_NAME}" "$*" >&2
  if [[ -n "${summary}" ]]; then
    printf 'WARN: %s\n' "$*" >> "${summary}"
  fi
}

parse_args() {
  while [[ $# -gt 0 ]]; do
    case "$1" in
      -s|--serial)       [[ $# -ge 2 ]] || die 1 "$1 needs a value"; serial="$2"; shift 2 ;;
      -o|--output)       [[ $# -ge 2 ]] || die 1 "$1 needs a value"; out_root="$2"; shift 2 ;;
      -p|--package)      [[ $# -ge 2 ]] || die 1 "$1 needs a value"; package="$2"; shift 2 ;;
      -n|--no-pull)      do_pull=0; shift ;;
      -z|--tar)          do_tar=1; shift ;;
      -C|--clear-logcat) clear_only=1; shift ;;
      -h|--help)         usage; exit 0 ;;
      *)                 usage >&2; die 1 "unknown option: $1" ;;
    esac
  done
  # The package name and serial are interpolated into device-side shell commands and paths: restrict them.
  if [[ ! "${package}" =~ ^[A-Za-z][A-Za-z0-9_]*(\.[A-Za-z][A-Za-z0-9_]*)+$ ]]; then
    die 1 "invalid package name: ${package}"
  fi
  if [[ -n "${serial}" && ! "${serial}" =~ ^[A-Za-z0-9._:-]+$ ]]; then
    die 1 "invalid serial: ${serial}"
  fi
}

# --- adb plumbing -----------------------------------------------------------------------------------------------
select_device() {
  command -v adb >/dev/null 2>&1 || die 2 "adb not found on PATH (install Android platform-tools)"

  local listing
  if ! listing="$(adb devices 2>&1)"; then
    die 2 "'adb devices' failed: ${listing}"
  fi

  local -a ready=() unauthorized=() offline=()
  local line dev state
  while IFS= read -r line; do
    line="${line%$'\r'}"
    [[ "${line}" == *$'\t'* ]] || continue
    dev="${line%%$'\t'*}"
    state="${line#*$'\t'}"
    state="${state%% *}"
    case "${state}" in
      device)       ready+=("${dev}") ;;
      unauthorized) unauthorized+=("${dev}") ;;
      *)            offline+=("${dev}:${state}") ;;
    esac
  done <<< "${listing}"

  local d
  if [[ -n "${serial}" ]]; then
    local found=0
    for d in "${ready[@]+"${ready[@]}"}"; do
      if [[ "${d}" == "${serial}" ]]; then found=1; fi
    done
    if [[ "${found}" -eq 0 ]]; then
      for d in "${unauthorized[@]+"${unauthorized[@]}"}"; do
        if [[ "${d}" == "${serial}" ]]; then
          die 2 "device ${serial} is unauthorized: unlock it and accept the USB debugging prompt, then retry"
        fi
      done
      die 2 "device ${serial} is not attached/ready (ready: ${ready[*]:-none}; other: ${offline[*]:-none})"
    fi
  else
    if [[ "${#ready[@]}" -eq 1 ]]; then
      serial="${ready[0]}"
    elif [[ "${#ready[@]}" -gt 1 ]]; then
      die 2 "multiple devices attached (${ready[*]}); choose one with -s <serial> or ANDROID_SERIAL"
    elif [[ "${#unauthorized[@]}" -gt 0 ]]; then
      die 2 "device ${unauthorized[0]} is unauthorized: unlock it and accept the USB debugging prompt, then retry"
    else
      die 2 "no authorized device attached (check the cable, 'adb devices', and Developer options > USB debugging)"
    fi
  fi
  adb_cmd=(adb -s "${serial}")
}

# capture <outfile> <description> <adb args...>: never aborts the script; failures become warnings.
capture() {
  local outfile="$1" what="$2"; shift 2
  if ! "${adb_cmd[@]}" "$@" > "${outfile}" 2> "${outfile}.stderr"; then
    warn "${what} failed (adb $*) - see ${outfile##*/}.stderr"
    return 0
  fi
  if [[ ! -s "${outfile}.stderr" ]]; then rm -f "${outfile}.stderr"; fi
  return 0
}

# --- collection steps -------------------------------------------------------------------------------------------
collect_device() {
  local d="${bundle}/device"
  mkdir -p "${d}"
  log "device properties"
  capture "${d}/getprop-all.txt" "getprop" shell getprop
  capture "${d}/pagesize.txt" "getconf PAGESIZE" shell getconf PAGESIZE
  capture "${d}/uname.txt" "uname -a" shell uname -a
  capture "${d}/cpuinfo-head.txt" "/proc/cpuinfo" shell 'head -n 40 /proc/cpuinfo'

  local key
  {
    printf '# key properties (adb shell getprop <key>)\n'
    for key in ro.product.manufacturer ro.product.model ro.product.device ro.product.name \
               ro.hardware ro.board.platform ro.soc.manufacturer ro.soc.model \
               ro.build.version.release ro.build.version.sdk ro.build.version.codename \
               ro.build.version.security_patch ro.build.fingerprint ro.build.type ro.build.tags \
               ro.product.cpu.abilist ro.product.cpu.abilist64 ro.product.cpu.abi \
               ro.hardware.vulkan ro.hardware.egl ro.opengles.version \
               ro.boot.verifiedbootstate ro.debuggable sys.boot_completed; do
      printf '%s=%s\n' "${key}" "$("${adb_cmd[@]}" shell getprop "${key}" 2>/dev/null | tr -d '\r' || true)"
    done
    printf 'getconf_PAGESIZE=%s\n' "$(tr -d '\r\n' < "${d}/pagesize.txt" 2>/dev/null || true)"
  } > "${d}/key-properties.txt" || warn "key property collection failed"

  # Best effort GPU/Vulkan facts. Not every build lets the shell user read these.
  capture "${d}/gpu-vkjson.json" "cmd gpu vkjson" shell cmd gpu vkjson
  capture "${d}/surfaceflinger-gles.txt" "dumpsys SurfaceFlinger (GLES lines)" \
    shell 'dumpsys SurfaceFlinger | grep -iE "GLES|Adreno|vulkan" | head -n 20'
}

collect_logcat() {
  local d="${bundle}/logcat"
  mkdir -p "${d}"
  log "logcat (dump, filtered views, avc, crash buffer)"
  capture "${d}/logcat-all.txt" "logcat -b all -d" logcat -b all -d -v threadtime
  capture "${d}/logcat-crash.txt" "logcat -b crash -d" logcat -b crash -d -v threadtime

  # Filtered views are produced on the host from the full dump, so nothing is lost if a filter is too narrow.
  # The repo defines no app/native logcat tag of its own (native code links liblog but never calls it), so filters
  # are by subsystem keyword, the package name, and the system tags that would carry a load/crash failure.
  if [[ -s "${d}/logcat-all.txt" ]]; then
    local pkg_re="${package//./\\.}"
    grep -iE 'xenia|xf7' "${d}/logcat-all.txt" > "${d}/filtered-xenia.txt" || true
    grep -iE 'adreno|kgsl|turnip|freedreno|vulkan|vk_icd|gralloc' "${d}/logcat-all.txt" > "${d}/filtered-gpu-vulkan.txt" || true
    grep -E 'avc: +(denied|granted)' "${d}/logcat-all.txt" > "${d}/filtered-avc.txt" || true
    # AVC denials that plausibly concern this app (package, memfd, ICD name, or an untrusted_app source context).
    grep -E 'avc: +denied' "${d}/logcat-all.txt" \
      | grep -E "${pkg_re}|xenia|memfd|vulkan\.ad08xx|untrusted_app" > "${d}/avc-denied-app-related.txt" || true
    grep -iE "${pkg_re}|xenia|dlopen|vulkan|SIGSEGV|SIGBUS|Fatal signal|FATAL EXCEPTION|backtrace" "${d}/logcat-all.txt" \
      | grep -E '(linker|libc|DEBUG|tombstoned|AndroidRuntime|ActivityManager|WindowManager)' > "${d}/filtered-crash-linker.txt" || true
  else
    warn "logcat-all.txt is empty; filtered views skipped"
  fi
}

collect_dumpsys() {
  local d="${bundle}/dumpsys"
  mkdir -p "${d}"
  log "dumpsys (thermalservice, ${package} meminfo/gfxinfo/package, input, device_state, dropbox)"
  capture "${d}/thermalservice.txt" "dumpsys thermalservice" shell dumpsys thermalservice
  capture "${d}/meminfo-app.txt" "dumpsys meminfo ${package}" shell dumpsys meminfo "${package}"
  capture "${d}/gfxinfo-app.txt" "dumpsys gfxinfo ${package}" shell dumpsys gfxinfo "${package}"
  capture "${d}/package-app.txt" "dumpsys package ${package}" shell dumpsys package "${package}"
  capture "${d}/device_state.txt" "dumpsys device_state" shell dumpsys device_state
  capture "${d}/input-head.txt" "dumpsys input (first 600 lines)" shell 'dumpsys input | head -n 600'
  capture "${d}/dropbox-native-crash.txt" "dumpsys dropbox data_app_native_crash" shell dumpsys dropbox --print data_app_native_crash
  capture "${d}/dropbox-app-crash.txt" "dumpsys dropbox data_app_crash" shell dumpsys dropbox --print data_app_crash
}

collect_app() {
  local d="${bundle}/app"
  mkdir -p "${d}"
  log "app process state"
  local pid_out
  pid_out="$("${adb_cmd[@]}" shell pidof "${package}" 2>/dev/null | tr -d '\r' || true)"
  pid_out="${pid_out%% *}"
  # Process ids are decimal; reject anything else before it reaches a device-side path.
  if [[ "${pid_out}" =~ ^[0-9]+$ ]]; then
    app_pid="${pid_out}"
    printf '%s\n' "${app_pid}" > "${d}/pid.txt"
    # run-as only works for debuggable builds (the debug APK); on a non-debuggable build these captures fail by design.
    capture "${d}/proc-maps-turnip.txt" "run-as maps (Turnip/memfd mappings)" \
      shell "run-as ${package} grep -E 'xenia_turnip_icd|vulkan[.]ad08xx|memfd:' /proc/${app_pid}/maps"
    capture "${d}/proc-status.txt" "run-as /proc/<pid>/status" shell "run-as ${package} cat /proc/${app_pid}/status"
  else
    printf 'not running\n' > "${d}/pid.txt"
    warn "${package} is not running: no pid, maps or status captured (launch the app and the scenario first)"
  fi
  capture "${d}/driver-files.txt" "run-as ls files/drivers" shell "run-as ${package} ls -laR files/drivers"
  capture "${d}/driver-registry.json" "run-as cat files/drivers/.driver-registry.json" \
    shell "run-as ${package} cat files/drivers/.driver-registry.json"
}

pull_diagnostics() {
  local d="${bundle}/diagnostics"
  mkdir -p "${d}"
  if [[ "${do_pull}" -eq 0 ]]; then
    printf 'skipped (--no-pull)\n' > "${d}/PULL_STATUS.txt"
    return 0
  fi
  log "pulling exported diagnostics ZIPs"
  # Location used by AppContainer.diagnosticZipPath(): getExternalFilesDir("diagnostics"), i.e.
  #   /sdcard/Android/data/<pkg>/files/diagnostics/xenia-diagnostics-<epoch-ms>.zip
  # with filesDir/diagnostics (internal; reachable only via run-as on debuggable builds) as the app's own fallback.
  local ext_dir="/sdcard/Android/data/${package}/files/diagnostics"
  local listing pulled=0 f
  listing="$("${adb_cmd[@]}" shell "ls ${ext_dir}/ 2>/dev/null" 2>/dev/null | tr -d '\r' || true)"
  while IFS= read -r f; do
    [[ "${f}" =~ ^xenia-diagnostics-[0-9]+\.zip$ ]] || continue
    if "${adb_cmd[@]}" pull "${ext_dir}/${f}" "${d}/${f}" >> "${d}/PULL_STATUS.txt" 2>&1; then
      pulled=$((pulled + 1))
    else
      warn "adb pull of ${ext_dir}/${f} failed"
    fi
  done <<< "${listing}"

  if [[ "${pulled}" -eq 0 ]]; then
    # Fallback: internal storage (debuggable builds only). exec-out keeps the ZIP bytes intact.
    local internal
    internal="$("${adb_cmd[@]}" shell "run-as ${package} ls files/diagnostics 2>/dev/null" 2>/dev/null | tr -d '\r' || true)"
    while IFS= read -r f; do
      [[ "${f}" =~ ^xenia-diagnostics-[0-9]+\.zip$ ]] || continue
      if "${adb_cmd[@]}" exec-out "run-as ${package} cat files/diagnostics/${f}" > "${d}/${f}" 2>> "${d}/PULL_STATUS.txt"; then
        pulled=$((pulled + 1))
      else
        warn "run-as copy of files/diagnostics/${f} failed"
      fi
    done <<< "${internal}"
  fi

  if [[ "${pulled}" -eq 0 ]]; then
    printf 'no xenia-diagnostics-*.zip found in %s (or internal files/diagnostics); use Thermal > Native runtime > "Export diagnostics ZIP" first\n' \
      "${ext_dir}" >> "${d}/PULL_STATUS.txt"
    log "no diagnostics ZIPs on the device yet (not an error)"
  else
    log "pulled ${pulled} diagnostics ZIP(s)"
  fi
  pulled_count="${pulled}"
}

count_matches() { # count_matches <extended-regex> <file>: prints 0 when the file is missing or has no match
  local n
  n="$(grep -cE "$1" "$2" 2>/dev/null || true)"
  printf '%s' "${n:-0}"
}

write_summary() {
  {
    printf 'Xenia Fold 7 diagnostics bundle\n'
    printf 'collected_utc=%s\n' "${stamp}"
    printf 'host=%s\n' "$(uname -n 2>/dev/null || echo unknown)"
    printf 'adb_version=%s\n' "$(adb version 2>/dev/null | head -n 1 | tr -d '\r')"
    printf 'serial=%s\n' "${serial}"
    printf 'package=%s\n' "${package}"
    printf '\n# device (from device/key-properties.txt)\n'
    grep -E '^(ro\.product\.(manufacturer|model|device)|ro\.hardware|ro\.board\.platform|ro\.build\.version\.(release|sdk)|ro\.product\.cpu\.abilist|ro\.build\.fingerprint|getconf_PAGESIZE)=' \
      "${bundle}/device/key-properties.txt" 2>/dev/null || true
    printf '\n# app\n'
    printf 'pid=%s\n' "${app_pid:-not running}"
    printf 'diagnostics_zips_pulled=%s\n' "${pulled_count}"
    printf 'avc_denied_total=%s\n' "$(count_matches 'avc: +denied' "${bundle}/logcat/logcat-all.txt")"
    printf 'avc_denied_app_related=%s\n' "$(count_matches '.' "${bundle}/logcat/avc-denied-app-related.txt")"
    printf 'fatal_signal_lines=%s\n' "$(count_matches 'Fatal signal|SIGSEGV|SIGBUS' "${bundle}/logcat/logcat-all.txt")"
    printf '\n# note\n'
    printf 'This bundle records what the device returned; it does not pass or fail any sign-off item by itself.\n'
    printf 'Pass/fail criteria: docs/operations/fold7-sideload-verification.md\n'
  } >> "${summary}"
}

main() {
  parse_args "$@"
  select_device

  if [[ "${clear_only}" -eq 1 ]]; then
    "${adb_cmd[@]}" logcat -b all -c || die 2 "adb logcat -c failed"
    log "logcat buffers cleared on ${serial}"
    exit 0
  fi

  stamp="$(date -u +%Y%m%dT%H%M%SZ)"
  bundle="${out_root%/}/xf7-diag-${serial//[^A-Za-z0-9._-]/_}-${stamp}"
  mkdir -p "${bundle}" || die 3 "cannot create ${bundle}"
  summary="${bundle}/SUMMARY.txt"
  : > "${summary}"

  log "device ${serial}, package ${package}"
  log "bundle: ${bundle}"
  collect_device
  collect_logcat
  collect_dumpsys
  collect_app
  pull_diagnostics
  write_summary

  if [[ "${do_tar}" -eq 1 ]]; then
    if tar -C "$(dirname "${bundle}")" -czf "${bundle}.tar.gz" "$(basename "${bundle}")"; then
      log "archive: ${bundle}.tar.gz"
    else
      warn "tar failed"
    fi
  fi

  log "done (${warnings} warning(s)); start with ${summary}"
}

main "$@"
