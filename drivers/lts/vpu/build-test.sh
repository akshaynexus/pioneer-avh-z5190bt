#!/usr/bin/env bash
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
guest=$1 stock=$2
mkdir -p "$guest/bin" "$guest/lib"
echo "68c4bc08b99b777f4cb1425627dd0105602618608c24284ad141ce52921ffa25  $stock/lib/modules/3.14.19/extra/vpu.ko" | sha256sum -c -
echo "fec06d697a3e640ec190f6ca0b8a26a40a5d5c274deddb30801ffd80163c8b6a  $stock/usr/lib/libvpu.so.0.0.0" | sha256sum -c -
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
lib=$here/../../../tools/lib
llvm-objcopy --dump-section ".text=$work/text" "$stock/lib/modules/3.14.19/extra/vpu.ko" "$work/stock.o"
rustc --edition=2021 -L "$lib" -Dwarnings "$here/reference.rs" -o "$work/reference"
LD_LIBRARY_PATH="$lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
    "$work/reference" "$work/text" > "$work/vpu-vectors.h"
for lib in libvpu libomxil-bellagio; do
    install -m755 "$stock/usr/lib/$lib.so.0.0.0" "$guest/lib/$lib.so.0"
done
for name in libdl.so.2 librt.so.1 libpthread.so.0 libm.so.6; do
    install -m755 "$stock/lib/${name%%.*}-2.19-2014.04.so" "$guest/lib/$name"
done
clang --target=armv7-linux-gnueabihf -march=armv7-a -mno-unaligned-access -Os -fPIC -I"$work" \
    -fuse-ld=lld -Wall -Wextra -Werror -nostdlib -fno-stack-protector \
    -Wl,--dynamic-linker=/lib/ld-linux-armhf.so.3 -Wl,-z,noexecstack \
    "$here/vpu-test.c" "$here/avc-test.c" "$guest/lib/libvpu.so.0" "$guest/lib/libc.so.6" \
    -o "$guest/bin/vpu-test"
