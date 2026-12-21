#!/usr/bin/env bash
# EC-2 / NG-6: no hardcoded 4096 / 0x1000 in Rust crates, C++ bridges or the C++ host, except lines tagged
# '// ALLOW_4KB_GUEST_OFFSET: ADR-0003' (the 0xE0000000 guest physical-remap emitter offset).
set -euo pipefail
# shellcheck source=_lib.sh
. "$(dirname "$(readlink -f "$0")")/_lib.sh"
HOST_DIR="$REPO_ROOT/emulator-core/src/main/cpp/host"
dirs=(); [ -d "$RUST_WS/crates" ] && dirs+=("$RUST_WS/crates"); [ -d "$BRIDGES_DIR" ] && dirs+=("$BRIDGES_DIR"); [ -d "$HOST_DIR" ] && dirs+=("$HOST_DIR")
[ ${#dirs[@]} -gt 0 ] || skip "no crates/, bridges/ or host/ yet"
hits=$(grep -rnEi --include='*.rs' --include='*.cpp' --include='*.cc' --include='*.h' --include='*.hpp' \
        '(^|[^0-9A-Za-z_])(4096|0x1000|4_096|0x1_000)([^0-9A-Za-z_]|$)' "${dirs[@]}" | grep -v 'ALLOW_4KB_GUEST_OFFSET: ADR-0003' || true)
if [ -n "$hits" ]; then echo "$hits" | sed 's/^/FAIL [EC-2] /'; exit 1; fi
echo "ok   [EC-2] no hardcoded 4 KiB constants"
