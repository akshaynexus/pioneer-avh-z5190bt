#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-only
set -euo pipefail
[[ $# == 2 ]] || { echo "Usage: $0 ROOT STOCK" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
dap=$here/../../../../linux-dap
mkdir -p "$1"
root=$(realpath "$1")
stock=$(realpath "$2")
[[ $root != / && $root != "$stock" ]]
work=$(mktemp -d "${TMPDIR:-/tmp}/avh-phone-audio.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
mkdir -p "$root"/{bin,lib,phone-audio}

# Work with a fresh guest or the libraries already installed by stage.sh.
library() {
    local src=$stock/$1 dest=$root/lib/$2
    echo "$3  $src" | sha256sum -c --quiet -
    if [[ -e $dest ]]; then
        cmp "$src" "$dest"
    else
        install -m755 "$src" "$dest"
    fi
}
library usr/lib/libasound.so.2.0.0 libasound.so.2 e6e47f206e19600098c7b663db741ac6424f0e7c9c8c62c2c13ca23600576f5d
library usr/lib/libisc.so libisc.so 02cbd0021f042df55e7d9a66e7fa3e76b78514612753aec7a4e24c8bfec2ba8a
library lib/ld-2.19-2014.04.so ld-linux-armhf.so.3 e40cb3807fa920aa26c66f11cb37bf4174d67e6166e63748f5194986949c552b
library lib/libc-2.19-2014.04.so libc.so.6 4d54200e25f6ed2c47e002573a8efe8f685d308fba37f2090c6d7a35e8e34569
library lib/libm-2.19-2014.04.so libm.so.6 9297a6077e6e57e8989cf292c93e03076784f6f792d0c5f2d779b0f4f8ba6dc6
library lib/libdl-2.19-2014.04.so libdl.so.2 f2d727c5004c5fc4a78b190d3e42910e9031bd5d1473abb3b1a4a9b36c7b205c
library lib/libpthread-2.19-2014.04.so libpthread.so.0 fbc9e5c6aa75cc780aa66b19c0620e6489c4a3f2d7709786f7f3978705ccb045
library lib/librt-2.19-2014.04.so librt.so.1 d94347ba96a961b35bfd88d51e289a3ba100188879d721ef47ff44776ee1a577

flags=(--target=armv7a-linux-gnueabihf -march=armv7-a -mfpu=vfpv3-d16 -mfloat-abi=hard
       -mno-unaligned-access -fPIC)
clang "${flags[@]}" -c "$dap/avh_arm_crt.S" -o "$work/start.o"
for app in avh-phone-pcm avh-phone-audio; do
    opts=()
    libs=("$root/lib/libasound.so.2" "$root/lib/libc.so.6")
    if [[ $app == avh-phone-audio ]]; then
        opts+=(-DAVH_VM_PEER)
        libs+=("$root/lib/libisc.so")
    fi
    clang "${flags[@]}" -std=c11 -Os -Wall -Wextra -Werror -I"$dap" "${opts[@]}" \
        -c "$here/avh-phone-audio.c" -o "$work/audio.o"
    ld.lld --dynamic-linker=/lib/ld-linux-armhf.so.3 -z relro -z noexecstack \
        -z max-page-size=0x1000 --hash-style=both -T "$dap/avh_arm_glibc219.ld" \
        "$work/start.o" "$work/audio.o" "${libs[@]}" \
        --as-needed "$root/lib/ld-linux-armhf.so.3" -o "$work/$app"
    install -m755 "$work/$app" "$root/bin/"
done
llvm-readelf --dynamic --dyn-symbols "$root/bin/avh-phone-pcm" > "$work/player.abi"
if grep -Eq 'libisc\.so|ISC_(read|write)' "$work/player.abi"; then
    echo "The managed player must not access the test controller." >&2
    exit 1
fi
install -m755 "$here/test.sh" "$root/phone-audio/"
cat > "$root/phone-audio/alsa.conf" <<'CONF'
pcm.hw {
    @args [ CARD DEV ]
    @args.CARD { type integer }
    @args.DEV { type integer }
    type hw
    card "gerda0"
    device $DEV
}
CONF
# 513 S16_LE stereo frames cross the 512-frame period by exactly one frame.
for ((i = 0; i < 171; i++)); do
    printf '\x00\x80\xff\x7f\x01\x00\xff\xff\x34\x12\xcd\xab'
done > "$root/phone-audio/stereo.raw"
