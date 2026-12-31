#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Build an independent Linux 6 receiver and an isolated phone simulator.
set -euo pipefail
[[ $# == 3 ]] || { echo "Usage: $0 ROOT WORK KERNEL" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../.." && pwd)
root=$(realpath "$1")
work=$(realpath "$2")
kernel=$(realpath "$3")
src=${LIVI_SOURCE:-"$repo/drivers/sources/LIVI"}
rev=7c2c06bcca270d3b349974bfc7f2aeb3687dfe2d
if [[ ! -e $src ]]; then
    if [[ ${AVH_STRICT_OFFLINE:-0} == 1 || -n ${LIVI_SOURCE:-} ]]; then
        echo "Missing LIVI checkout at $src. Provide LIVI_SOURCE with commit $rev." >&2
        exit 1
    fi
    git init -q "$work/livi-source"
    git -C "$work/livi-source" fetch -q --depth=1 https://github.com/f-io/LIVI.git "$rev"
    git -C "$work/livi-source" update-ref refs/heads/avh-pinned "$rev"
    mv -T "$work/livi-source" "$src"
fi
clang -std=c11 -Wall -Wextra -Werror "$here/fixture-test.c" -o "$work/fixture-test"
"$work/fixture-test"
"$here/prepare.sh" "$work/project" "$src"
export AVH_CACHE=${AVH_CACHE:-"$repo/drivers/sources"}
export AVH_MUSL_SYSROOT="$work/sysroot"
"$here/video/build.sh" "$root/bin" "$work/video"
export CARGO_TARGET_DIR=${AVH_PROJECTION_TARGET:-"$work/projection-target"}
(
    cd "$repo"
    cargo build -j "${JOBS:-$(nproc)}" --locked --release --target armv7-unknown-linux-musleabihf \
        -p avh-receiver --features projection,bluez
    install -m755 "${CARGO_TARGET_DIR:-target}/armv7-unknown-linux-musleabihf/release/avh-receiver" "$root/bin/"
)
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER=${CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER:-rust-lld}
export CC_armv7_unknown_linux_musleabihf=clang AR_armv7_unknown_linux_musleabihf=llvm-ar
export CFLAGS_armv7_unknown_linux_musleabihf="--sysroot=$AVH_MUSL_SYSROOT -isystem $kernel/usr/include -march=armv7-a -mfpu=vfpv3-d16 -mfloat-abi=hard -mno-unaligned-access"
export CARGO_PROFILE_RELEASE_STRIP=symbols CARGO_PROFILE_RELEASE_OPT_LEVEL=2 CARGO_PROFILE_RELEASE_PANIC=abort
if [[ ${AVH_STRICT_OFFLINE:-0} == 1 ]]; then export CARGO_NET_OFFLINE=true; fi
target=armv7-unknown-linux-musleabihf
cd "$work/project/native"
build=(cargo build --release --locked -j "${JOBS:-$(nproc)}" --target "$target" -p avh-projection)
"${build[@]}"
install -m755 "$CARGO_TARGET_DIR/$target/release/avh-projection" "$root/bin/"
"${build[@]}" --features loopback
install -m755 "$CARGO_TARGET_DIR/$target/release/avh-projection" "$root/bin/avh-projection-lab"
install -Dm644 ../NOTICE "$root/usr/share/doc/avh-projection/NOTICE"
install -m644 ../LICENSE "$root/usr/share/doc/avh-projection/"
printf '%s\n' "$rev" > "$root/usr/share/doc/avh-projection/LIVI.commit"
chmod 700 "$root/phone-audio"
"$here/video/fixture.sh" "$root/phone-audio/main.h264" baseline
rustc --edition=2021 -O "$here/video/reference.rs" -o "$work/reference"
"$work/reference" "$root/phone-audio/main.h264" "$root/phone-audio/main.rgb565" "$root/phone-audio/live.rgb565" > "$root/phone-audio/main.summary"
