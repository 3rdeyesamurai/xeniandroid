# shellcheck shell=bash
# _lib.sh — shared helpers for scripts/profiling/*.sh (source, do not execute).
#
# Exit-code convention for every profiling script:
#   0 capture written, 1 bad usage, 2 adb missing / no usable device / preflight failed,
#   3 output directory could not be created, 4 capture or check failed on the device.
#
# adb is taken from $ADB when set (e.g. ADB=/mnt/c/Users/<you>/AppData/Local/Android/Sdk/platform-tools/adb.exe
# under WSL), else from PATH. Nothing here writes to the device except the caller's own stamped files.
# shellcheck disable=SC2034  # serial / adb_cmd / device_sdk are read by the scripts that source this file

readonly XF7_DEFAULT_PACKAGE="com.xenia.fold7"
PROFILING_DIR="$(cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")" && pwd)"
SCRIPT_NAME="${SCRIPT_NAME:-${0##*/}}"

serial="${ANDROID_SERIAL:-}"
adb_bin="${ADB:-adb}"
adb_cmd=("${adb_bin}")
device_sdk=""

die() { # die <exit-code> <message...>
  local code="$1"; shift
  printf 'error: %s\n' "$*" >&2
  exit "${code}"
}

log() { printf '[%s] %s\n' "${SCRIPT_NAME}" "$*"; }

warn() { printf '[%s] warning: %s\n' "${SCRIPT_NAME}" "$*" >&2; }

# need_value <option> <remaining-arg-count>
need_value() { [[ "$2" -ge 2 ]] || die 1 "$1 needs a value"; }

validate_package() {
  # The package name is interpolated into device-side shell commands and paths: restrict it.
  if [[ ! "$1" =~ ^[A-Za-z][A-Za-z0-9_]*(\.[A-Za-z][A-Za-z0-9_]*)+$ ]]; then
    die 1 "invalid package name: $1"
  fi
}

validate_uint() { # validate_uint <option> <value>
  [[ "$2" =~ ^[0-9]+$ ]] || die 1 "$1 must be a non-negative integer (got: $2)"
}

# --- adb plumbing -----------------------------------------------------------------------------------------------
select_device() {
  if [[ "${adb_bin}" == */* ]]; then
    [[ -x "${adb_bin}" ]] || die 2 "\$ADB=${adb_bin} is not an executable file"
  else
    command -v "${adb_bin}" >/dev/null 2>&1 \
      || die 2 "adb not found on PATH (install Android platform-tools, or set ADB=/path/to/adb[.exe])"
  fi
  if [[ -n "${serial}" && ! "${serial}" =~ ^[A-Za-z0-9._:-]+$ ]]; then
    die 1 "invalid serial: ${serial}"
  fi

  local listing
  if ! listing="$("${adb_bin}" devices 2>&1)"; then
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
  adb_cmd=("${adb_bin}" -s "${serial}")
  export ANDROID_SERIAL="${serial}"
}

# adb_sh <command string>: device shell, CR stripped, never aborts the caller.
adb_sh() { "${adb_cmd[@]}" shell "$1" 2>/dev/null | tr -d '\r' || true; }

require_sdk() { # require_sdk <min-api> <feature>
  device_sdk="$(adb_sh 'getprop ro.build.version.sdk')"
  [[ "${device_sdk}" =~ ^[0-9]+$ ]] || die 2 "could not read ro.build.version.sdk from ${serial}"
  if [[ "${device_sdk}" -lt "$1" ]]; then
    die 2 "$2 needs Android API $1+; device ${serial} reports API ${device_sdk}"
  fi
}

require_installed() { # require_installed <package>
  local path
  path="$(adb_sh "pm path $1")"
  [[ "${path}" == package:* ]] || die 2 "package $1 is not installed on ${serial} (install the debug or a profileable APK first)"
}

# require_profileable <package>: debuggable or profileable-by-shell app, or a userdebug/eng device (ro.debuggable=1).
require_profileable() {
  local pkg="$1" dump
  if [[ "$(adb_sh 'getprop ro.debuggable')" == "1" ]]; then
    log "device is debuggable (userdebug/eng): any app can be profiled"
    return 0
  fi
  dump="$(adb_sh "dumpsys package ${pkg}")"
  if grep -qE 'pkgFlags=\[[^]]*DEBUGGABLE' <<< "${dump}"; then
    log "${pkg} is debuggable"
    return 0
  fi
  if grep -qiE 'PROFILEABLE' <<< "${dump}"; then
    log "${pkg} is profileable"
    return 0
  fi
  die 2 "${pkg} is neither debuggable nor profileable on a user build: install the debug APK, or a build whose manifest has <profileable android:shell=\"true\"/>, or use a userdebug device"
}

app_pid() { # app_pid <package>: prints the first pid, or nothing
  local p
  p="$(adb_sh "pidof $1")"
  p="${p%% *}"
  if [[ "${p}" =~ ^[0-9]+$ ]]; then printf '%s' "${p}"; fi
}

utc_stamp() { date -u +%Y%m%dT%H%M%SZ; }

make_run_dir() { # make_run_dir <parent> <prefix>: prints the created directory
  local dir="${1%/}/$2-${serial//[^A-Za-z0-9._-]/_}-$(utc_stamp)"
  mkdir -p "${dir}" || die 3 "cannot create ${dir}"
  printf '%s' "${dir}"
}

# run_perfetto <local .pbtx> <run dir> <trace basename>: records on the device and pulls <run dir>/<basename>.
# The config goes to /data/misc/perfetto-configs (shell-writable on Android 12+, readable by perfetto under
# SELinux, unlike /data/local/tmp); if that push fails it is streamed over stdin instead. Only the two files this
# call created are removed from the device afterwards.
run_perfetto() {
  local cfg="$1" dir="$2" name="$3"
  local dev_cfg="/data/misc/perfetto-configs/${name}.pbtx"
  local dev_trace="/data/misc/perfetto-traces/${name}.perfetto-trace"
  local rc=0 pushed=0

  if "${adb_cmd[@]}" push "${cfg}" "${dev_cfg}" > "${dir}/perfetto-push.log" 2>&1; then
    pushed=1
    log "recording (config ${dev_cfg}) - perfetto runs in the foreground until duration_ms elapses"
    "${adb_cmd[@]}" shell perfetto --txt -c "${dev_cfg}" -o "${dev_trace}" > "${dir}/perfetto.log" 2>&1 || rc=$?
  else
    warn "push to ${dev_cfg} failed (see perfetto-push.log); streaming the config over stdin"
    log "recording - perfetto runs in the foreground until duration_ms elapses"
    "${adb_cmd[@]}" shell perfetto --txt -c - -o "${dev_trace}" < "${cfg}" > "${dir}/perfetto.log" 2>&1 || rc=$?
  fi
  tr -d '\r' < "${dir}/perfetto.log" >&2 || true

  local pull_rc=0
  "${adb_cmd[@]}" pull "${dev_trace}" "${dir}/${name}.perfetto-trace" >> "${dir}/perfetto.log" 2>&1 || pull_rc=$?
  "${adb_cmd[@]}" shell rm -f "${dev_trace}" >/dev/null 2>&1 || true
  if [[ "${pushed}" -eq 1 ]]; then "${adb_cmd[@]}" shell rm -f "${dev_cfg}" >/dev/null 2>&1 || true; fi

  [[ "${rc}" -eq 0 ]] || die 4 "perfetto exited with ${rc} (see ${dir}/perfetto.log)"
  [[ "${pull_rc}" -eq 0 && -s "${dir}/${name}.perfetto-trace" ]] \
    || die 4 "trace pull failed or trace is empty (see ${dir}/perfetto.log)"
  log "trace: ${dir}/${name}.perfetto-trace ($(wc -c < "${dir}/${name}.perfetto-trace") bytes)"
}

write_device_facts() { # write_device_facts <file>
  local key
  {
    printf 'collected_utc=%s\nserial=%s\n' "$(utc_stamp)" "${serial}"
    for key in ro.product.model ro.board.platform ro.build.version.release ro.build.version.sdk \
               ro.build.type ro.build.fingerprint ro.debuggable; do
      printf '%s=%s\n' "${key}" "$(adb_sh "getprop ${key}")"
    done
    printf 'getconf_PAGE_SIZE=%s\n' "$(adb_sh 'getconf PAGE_SIZE')"
    printf 'uname_r=%s\n' "$(adb_sh 'uname -r')"
  } > "$1"
}
