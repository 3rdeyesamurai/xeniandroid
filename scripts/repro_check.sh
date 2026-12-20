#!/usr/bin/env bash
# Forwarder: canonical location is scripts/ci/repro_check.sh (GATE-C10). Both paths work.
exec "$(dirname "$(readlink -f "$0")")/ci/repro_check.sh" "$@"
