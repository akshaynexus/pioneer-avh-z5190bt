#!/usr/bin/env bash
# SPDX-License-Identifier: LGPL-2.1-or-later
set -euo pipefail
[[ $# == 1 ]] || { echo "Usage: $0 /path/to/avh-video-sink" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
sink=$(realpath "$1")
tmp=$(mktemp -d "${TMPDIR:-/tmp}/avh-video-test.XXXXXXXX")
trap 'rm -rf -- "$tmp"' EXIT
cd "$tmp"
# Cross-check every row width and all color transforms in the actual ARM
# instructions. The freestanding test needs no sysroot or packaged programs.
clang --target=armv7-linux-gnueabihf -mcpu=cortex-a9 -mno-unaligned-access \
    -mfpu=neon -mfloat-abi=hard -nostdlib -ffreestanding -fno-stack-protector \
    -static -fuse-ld=lld -O2 -Wall -Wextra -Werror "$here/pixels-test.c" -o pixels-test
timeout 30 "${QEMU_ARM:-qemu-arm}" -cpu cortex-a9 ./pixels-test
echo AVH-VIDEO-PIXELS-PASS
rustc --edition=2021 -O "$here/reference.rs" -o reference
arm=(timeout 30 "${QEMU_ARM:-qemu-arm}" -cpu cortex-a9 "$sink")
llvm-readelf -A "$sink" | grep -A1 CPU_unaligned_access | grep 'Not Permitted' >/dev/null
if llvm-readelf -l "$sink" | grep INTERP >/dev/null; then
    echo "Unexpected dynamic ARM interpreter" >&2
    exit 1
fi

for profile in baseline high; do
    "$here/fixture.sh" "$profile.h264" "$profile"
    ffprobe -v error -show_entries stream=profile,has_b_frames -of default=nw=1 "$profile.h264" >info
    if [[ $profile == baseline ]]; then
        grep -Eq '^profile=(Constrained )?Baseline$' info
        grep -Fxq 'has_b_frames=0' info
    else
        grep -Fxq 'profile=High' info
        grep -Eq '^has_b_frames=[1-9]' info
    fi
    ./reference "$profile.h264" "$profile.rgb565" >expected
    "${arm[@]}" --check <"$profile.h264" >stdout 2>actual
    [[ ! -s stdout ]]
    cmp expected actual
    cat actual
done

# Split the first start code and SPS across writes to a running decoder.
{
    for length in 1 1 1 2 3 5 8 13 89 257 641 4096; do
        head -c "$length"
        sleep 0.005
    done
    cat
} <high.h264 | "${arm[@]}" --check >stdout 2>actual
[[ ! -s stdout ]]
cmp expected actual

# A second SPS changes dimensions and range. Decode reference segments
# separately so host ffmpeg cannot silently rescale one to the other.
ffmpeg -v error -nostdin -f lavfi -i testsrc2=size=1280x720:rate=30 -frames:v 3 \
    -c:v libx264 -threads 1 -profile:v high -bf 2 -colorspace bt709 \
    -color_range pc -pix_fmt yuvj420p -f h264 hd.h264
for clip in baseline hd; do
    ffmpeg -v error -nostdin -i "$clip.h264" -f rawvideo -
done | ./reference --switch >expected
cat baseline.h264 hd.h264 | "${arm[@]}" --check >stdout 2>actual
[[ ! -s stdout ]]
cmp expected actual
cat actual

expect_error() {
    local want=$1 got=0
    shift
    "${arm[@]}" "$@" >stdout 2>actual || got=$?
    [[ $got == "$want" && ! -s stdout && -s actual ]]
    ! grep -q '^AVH-VIDEO ' actual
}
expect_error 2 </dev/null
expect_error 2 /tmp/wrong-fb <baseline.h264
expect_error 1 --check </dev/null
printf 'invalid stream\n' | expect_error 1 --check
head -c 16 high.h264 | expect_error 1 --check
ffmpeg -v error -nostdin -f lavfi -i color=size=2112x1152 -frames:v 1 \
    -c:v libx264 -threads 1 -preset ultrafast -f h264 oversize.h264
expect_error 1 --check <oversize.h264
ffmpeg -v error -nostdin -f lavfi -i testsrc=size=128x64 -frames:v 1 \
    -c:v libx264 -threads 1 -pix_fmt yuv444p -f h264 other.h264
expect_error 1 --check <other.h264
echo AVH-VIDEO-CHECK-PASS
