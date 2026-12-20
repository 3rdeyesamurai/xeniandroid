#!/usr/bin/env bash
# scripts/pgo/ingest-profdata.sh
# Merges user-supplied Fold 7 .profraw traces via llvm-profdata for Rust and/or C++ NDK r29.
# Keeps Rust (LLVM 21.1.8) and C++ NDK r29 (LLVM 21.0.0) profile sets strictly separate (ADR-0006).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
PIPELINE_DIR="${REPO_ROOT}/tools/data-pipeline"
XENIA_TOOLCHAINS="${XENIA_TOOLCHAINS:-/workspace/toolchains}"

if [ -f "${XENIA_TOOLCHAINS}/env.sh" ]; then
  # shellcheck disable=SC1091
  . "${XENIA_TOOLCHAINS}/env.sh"
fi

if ! command -v uv >/dev/null 2>&1; then
  echo "error: 'uv' is required to run xenia-pgo (see tools/data-pipeline/pyproject.toml)" >&2
  exit 2
fi

exec uv run --project "${PIPELINE_DIR}" xenia-pgo ingest "$@"
