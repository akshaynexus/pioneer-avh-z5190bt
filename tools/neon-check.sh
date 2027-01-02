#!/usr/bin/env bash
# The controller and the Material object are compiled soft float. Only the
# avh_neon_* loops in panel/port/avh811/pixels.S may use VFP or NEON.
#   audit FILE     check every instruction of an ARM object or executable
#   compare LIB    run the NEON and portable loops and compare every frame
set -euo pipefail
cd "$(dirname "$0")/.."
export LC_ALL=C
fail() { echo "$*" >&2; exit 1; }
[[ $# == 2 && -f $2 ]] || fail "Usage: $0 audit FILE | compare LIB"
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
loops=(avh_neon_probe avh_neon_span avh_neon_lerp avh_neon_blend)

audit() {
    local file=$1
    # Link an object at fixed addresses, so sections do not overlap.
    if llvm-readelf -h "$file" | grep -q 'Type: *REL'; then
        ld.lld -m armelf -static -e 0 --defsym=material_board_fault=0 "$file" -o "$scratch/linked"
        file=$scratch/linked
    fi
    llvm-readelf -sW "$file" > "$scratch/symbols"
    llvm-objdump -d --no-show-raw-insn --triple=armv7a --mattr=+neon,+vfp3,+d32,+fp16,+vfp4 \
        "$file" > "$scratch/code"
    # Use the symbols' sizes. Stripped functions after a loop have no name.
    awk -v names="${loops[*]}" '
        function hex(s,   i, v) {
            for (i = 1; i <= length(s); i++) v = v * 16 + index("0123456789abcdef", substr(s, i, 1)) - 1
            return v
        }
        BEGIN { n = split(names, name, " "); for (i in name) want[name[i]] = 1 }
        FNR == NR {
            if ($4 == "FUNC" && $8 in want) { lo[$8] = hex($2); hi[$8] = lo[$8] + $3; if ($3 > 0) found++ }
            next
        }
        !/^ *[0-9a-f]+:/ { next }
        {
            total++
            at = $1; sub(/:$/, "", at); at = hex(at); op = $2; inside = 0
            for (s in lo) if (at >= lo[s] && at < hi[s]) inside = 1
            float = op ~ /^(v|f[ls]d|fst|ldc|stc|cdp|mcrr|mrrc)/ ||
                    (op ~ /^(mrc|mcr)/ && $3 !~ /^p15,/)
            if (!float) next
            if (!inside) { print "VFP or NEON outside the pixel loops:" $0; bad = 1; next }
            used++
            # Ranges only name their ends, and d8-d15 lie between d0 and d16.
            line = $0; sub(/^ *[0-9a-f]+:/, "", line)
            while (match(line, /[dqs][0-9]+(-[dqs][0-9]+)?/)) {
                r = substr(line, RSTART, RLENGTH); line = substr(line, RSTART + RLENGTH)
                split(r, e, "-"); a = substr(e[1], 2) + 0; b = e[2] == "" ? a : substr(e[2], 2) + 0
                k = substr(r, 1, 1)
                if (k == "q") { a *= 2; b = 2 * b + 1 } else if (k == "s") { a = int(a / 2); b = int(b / 2) }
                if (a <= 15 && b >= 8) { print "Callee-saved register:" $0; bad = 1 }
            }
        }
        END {
            if (found != n) { print "Missing pixel loops: " found + 0 " of " n; bad = 1 }
            if (total < 10000 || used < 50) { print "Incomplete disassembly"; bad = 1 }
            if (!bad) print "VFP/NEON audit: " used " instructions in " n " pixel loops, none in the other " total - used "."
            exit bad
        }' "$scratch/symbols" "$scratch/code" || fail "Unexpected VFP or NEON use in $1."
}

compare() {
    clang --target=armv7a-none-eabi -std=c11 -marm -mfloat-abi=soft -mno-unaligned-access \
        -ffreestanding -fno-builtin -Werror -Wall -Wextra -O2 \
        -c panel/tests/neon_harness.c -o "$scratch/harness.o"
    ld.lld -m armelf -static -e _start --no-undefined --gc-sections \
        "$scratch/harness.o" "$1" -o "$scratch/harness"
    local qemu=${QEMU_ARM:-qemu-arm}
    "$qemu" -cpu cortex-a9 "$scratch/harness" > "$scratch/portable" & local first=$!
    "$qemu" -cpu cortex-a9 "$scratch/harness" neon > "$scratch/neon" ||
        fail "The NEON loops differ from the portable ones, or a step failed ($?)."
    wait "$first" || fail "A step failed with the portable loops ($?)."
    cmp "$scratch/portable" "$scratch/neon" || fail "NEON changes the screen."
    local frames
    frames=$(wc -l < "$scratch/neon")
    (( frames >= 100 )) || fail "Only $frames frames."
    echo "NEON pixel loops: random input and $frames screens match the portable loops exactly."
}

case $1 in
    audit|compare) "$1" "$2" ;;
    *) fail "Unknown check: $1" ;;
esac
