#!/usr/bin/env bash
# Stage the ARM decoder and three known stereo frames only in the lab initramfs.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$1
bin=$2
export LC_ALL=C
[[ -x $bin ]]
llvm-readelf -h "$bin" | grep -E 'Machine: +ARM$' >/dev/null
if llvm-readelf -l "$bin" | grep -w INTERP >/dev/null; then
    echo 'The audio lab requires the static ARMv7 musl executable.' >&2
    exit 1
fi
install -m755 "$bin" "$root/bin/avh-audio"
llvm-strip --strip-all "$root/bin/avh-audio"

mkdir "$root/audio24"
# Preset B has flat EQ, full-range stereo and no subwoofer.
sed 's/"now": 0,/"now": 1,/' "$here/../../fixtures/avh-settings.json" > "$root/audio24/settings.json"
grep -q '"now": 1,' "$root/audio24/settings.json"

# Big-endian length 26, stereo ALAC partial frame (uncompressed), end tag.
# Signed 24-bit pairs: (5, -7), (0x12345, -0x54321), (8388607, -8388608).
printf '\x00\x00\x00\x1a\x20\x00\x12\x00\x00\x00\x06\x00\x00\x0b\xff\xff\xf2\x02\x46\x8b\xf5\x79\xbe\xff\xff\xff\x00\x00\x01\xc0' > "$root/audio24/frame"
# Independent expectation after 0.19 input gain, rounded to signed S24_LE.
# Left/right pairs: (1, -1), (14167, -65524), (1593835, -1593836).
printf '\x01\x00\x00\x00\xff\xff\xff\xff\x57\x37\x00\x00\x0c\x00\xff\xff\xeb\x51\x18\x00\x14\xae\xe7\xff' > "$root/audio24/expected"
