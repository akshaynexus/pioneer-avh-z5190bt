#!/usr/bin/env bash
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$1 kernel=$2 work=$3
mkdir "$work"
cp "$here/"{Kbuild,aoa-acs.c,g_avh_lab.c} "$work/"
make -s -j"${JOBS:-$(nproc)}" -C "$kernel" ARCH=arm LLVM=1 M="$work" KCFLAGS=-mno-unaligned-access W=1 modules
install -m644 "$work/"{aoa-acs,g_avh_lab}.ko "$root/lib/"
lib=$here/../../../tools/lib
rustc --edition=2021 -Dwarnings -L "$lib" "$here/stock.rs" -o "$work/stock"
LD_LIBRARY_PATH="$lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" "$work/stock" "$4"
rustc --edition=2021 -Dwarnings --target armv7-unknown-linux-musleabihf -C linker=rust-lld \
    -C opt-level=s -C strip=symbols -C panic=abort "$here/test.rs" -o "$root/bin/aoa-test"
