#!/usr/bin/env bash
# scripts/profiling/perfetto-gpu.sh
#
# Records scripts/profiling/perfetto-gpu.pbtx on the device: GPU render stages, GPU counters, power/gpu_frequency,
# gpu_mem/gpu_mem_total, SurfaceFlinger frame timeline, scheduling and the app's atrace sections, then pulls the
# trace. Purpose: compare per-frame GPU work between builds in a thermally invariant way, never raw throttled FPS
# (verification protocol step 5). RenderDoc / Snapdragon Profiler frame captures (load/store ops, UBWC) are a
# separate manual step: see docs/ops/profiling.md.
#
# Requires: Android 12+ for frametimeline and android.gpu.memory; no root. gpu.renderstages / gpu.counters only
# appear if the GPU driver registers a Perfetto producer (checked with `perfetto --query`, saved to the run dir).
# Documented in docs/ops/profiling.md.

set -euo pipefail

SCRIPT_NAME="${0##*/}"
# shellcheck source=scripts/profiling/_lib.sh
. "$(dirname "$(readlink -f "$0")")/_lib.sh"

package="${XF7_DEFAULT_PACKAGE}"
out_root="./xf7-profiling"
duration_s=20
config="${PROFILING_DIR}/perfetto-gpu.pbtx"
renderstages_ds=""
counters_ds=""
require_running=1

usage() {
  cat <<EOF
Usage: ${SCRIPT_NAME} [options]

Record a Perfetto GPU trace of the app with ${config##*/} and pull it.

Options:
  -s, --serial <serial>        Target device (default: \$ANDROID_SERIAL, else the only attached device)
  -p, --package <name>         Application id for atrace_apps (default: ${XF7_DEFAULT_PACKAGE})
  -o, --output <dir>           Parent directory for the run (default: ${out_root})
  -d, --duration <seconds>     Recording length (default: ${duration_s})
  -c, --config <file>          Trace config to use (default: ${config})
      --renderstages-ds <name> Force the render-stages data-source name (default: auto from perfetto --query)
      --counters-ds <name>     Force the GPU counters data-source name (default: auto from perfetto --query)
      --allow-not-running      Record even if the app is not running
  -h, --help                   Show this help and exit

Exit status: 0 trace written, 1 bad usage, 2 adb/device/preflight failure, 3 output dir error, 4 capture failed.

Examples:
  ${SCRIPT_NAME} -d 30
  ${SCRIPT_NAME} --counters-ds gpu.counters.adreno -o ~/xf7-gpu
EOF
}

parse_args() {
  while [[ $# -gt 0 ]]; do
    case "$1" in
      -s|--serial)        need_value "$1" $#; serial="$2"; shift 2 ;;
      -p|--package)       need_value "$1" $#; package="$2"; shift 2 ;;
      -o|--output)        need_value "$1" $#; out_root="$2"; shift 2 ;;
      -d|--duration)      need_value "$1" $#; duration_s="$2"; shift 2 ;;
      -c|--config)        need_value "$1" $#; config="$2"; shift 2 ;;
      --renderstages-ds)  need_value "$1" $#; renderstages_ds="$2"; shift 2 ;;
      --counters-ds)      need_value "$1" $#; counters_ds="$2"; shift 2 ;;
      --allow-not-running) require_running=0; shift ;;
      -h|--help)          usage; exit 0 ;;
      *)                  usage >&2; die 1 "unknown option: $1" ;;
    esac
  done
  validate_package "${package}"
  validate_uint --duration "${duration_s}"
  [[ "${duration_s}" -ge 1 ]] || die 1 "--duration must be at least 1 second"
  [[ -f "${config}" ]] || die 1 "config ${config} not found"
  local ds
  for ds in "${renderstages_ds}" "${counters_ds}"; do
    if [[ -n "${ds}" && ! "${ds}" =~ ^[A-Za-z0-9_.]+$ ]]; then die 1 "invalid data-source name: ${ds}"; fi
  done
}

# pick_ds <query output> <prefix>: <prefix> itself if registered, else the first registered name starting with it,
# else nothing.
pick_ds() {
  local names
  names="$(grep -oE "\\b${2//./\\.}[A-Za-z0-9_.]*" <<< "$1" | sort -u || true)"
  [[ -n "${names}" ]] || return 0
  if grep -qxF "$2" <<< "${names}"; then
    printf '%s' "$2"
  else
    if [[ "$(wc -l <<< "${names}")" -gt 1 ]]; then
      warn "several $2* data sources registered (${names//$'\n'/, }); using the first, override with --${2#gpu.}-ds"
    fi
    head -n 1 <<< "${names}"
  fi
}

main() {
  parse_args "$@"
  select_device
  require_sdk 31 "frametimeline and android.gpu.memory"
  require_installed "${package}"
  if [[ -z "$(app_pid "${package}")" ]]; then
    [[ "${require_running}" -eq 0 ]] \
      || die 2 "${package} is not running: launch it and the scene to measure first, or pass --allow-not-running"
    warn "${package} is not running; the trace will hold no frames from it"
  fi

  local dir
  dir="$(make_run_dir "${out_root}" xf7-perfetto-gpu)"
  write_device_facts "${dir}/device.txt"
  log "run directory: ${dir}"

  local query
  query="$(adb_sh 'perfetto --query')"
  printf '%s\n' "${query}" > "${dir}/perfetto-query.txt"
  [[ -n "${renderstages_ds}" ]] || renderstages_ds="$(pick_ds "${query}" gpu.renderstages)"
  [[ -n "${counters_ds}" ]] || counters_ds="$(pick_ds "${query}" gpu.counters)"
  [[ -n "${renderstages_ds}" ]] || warn "no gpu.renderstages* data source registered (see perfetto-query.txt); render stages will be absent"
  [[ -n "${counters_ds}" ]] || warn "no gpu.counters* data source registered (see perfetto-query.txt); GPU counters will be absent"

  local cfg="${dir}/perfetto-gpu.pbtx"
  sed -e "s/^duration_ms: [0-9]*/duration_ms: $((duration_s * 1000))/" \
      -e "s/\"com\\.xenia\\.fold7\"/\"${package}\"/" \
      -e "s/name: \"gpu\\.renderstages\"/name: \"${renderstages_ds:-gpu.renderstages}\"/" \
      -e "s/name: \"gpu\\.counters\"/name: \"${counters_ds:-gpu.counters}\"/" \
      "${config}" > "${cfg}"
  log "data sources: ${renderstages_ds:-gpu.renderstages (not registered)}, ${counters_ds:-gpu.counters (not registered)}"

  run_perfetto "${cfg}" "${dir}" "xf7-gpu-$(utc_stamp)"
  log "compare GPU busy time per frame at matched gpu_frequency, not FPS (docs/ops/profiling.md)"
}

main "$@"
