#!/usr/bin/env bash
# manual triage helper: prints every SVE/SVE2/SME instruction in one .so (no output == clean)
llvm-objdump -d --no-show-raw-insn --mattr=+all "$1" | awk -F'\t' '
  /^ +[0-9a-f]+:/ { m=$2; o=$3; sub(/\/\/.*$/,"",o); gsub(/<[^>]*>/,"",o)
    if (m ~ /^(rdvl|addvl|addpl|rdsvl|addsvl|addspl|ctermeq|ctermne|rdffr|setffr|smstart|smstop|cntp|ptrues?|pfalse)$/ ||
        m ~ /^cnt[bhwd]$/ || m ~ /^(sq|uq)?(inc|dec)[bhwdp]$/ || m ~ /^while(lt|le|lo|ls|gt|ge|hi|hs|rw|wr)$/ ||
        o ~ /(^|[^A-Za-z0-9_.#])(z([0-9]|[12][0-9]|3[01])|p([0-9]|1[0-5])|pn([0-9]|1[0-5])|za[0-9]*[hv]?|zt0)([^0-9A-Za-z_]|$)/) print }'
