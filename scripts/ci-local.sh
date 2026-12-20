#!/usr/bin/env bash
# Forwarder: canonical location is scripts/ci/ci-local.sh (AGENTS.md §6 / repo-layout.md). Both paths work.
exec "$(dirname "$(readlink -f "$0")")/ci/ci-local.sh" "$@"
