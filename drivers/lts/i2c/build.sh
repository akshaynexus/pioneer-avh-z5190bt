#!/usr/bin/env bash
set -euo pipefail
[[ $# == 4 ]] || { echo "Usage: $0 GUEST-ROOT KERNEL-TREE STOCK-ROOT AVH" >&2; exit 2; }
guest=$(realpath "$1")
kernel=$(realpath "$2")
stock=$(realpath "$3")
avh=$(realpath "$4")
[[ $guest != / && -f $kernel/include/config/kernel.release ]]
grep -Fxq 'kernel/drivers/i2c/busses/i2c-mn.ko' "$stock/lib/modules/3.14.19/modules.builtin"
grep -Fxq 'CONFIG_I2C_CHARDEV=y' "$kernel/.config"
echo "f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269  $avh" | sha256sum -c --quiet -
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../.." && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/avh-i2c.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
mkdir -p "$guest/lib" "$guest/bin"
cp "$here"/{Kbuild,i2c-mn.c} "$work/"
make -s -j"${JOBS:-$(nproc)}" -C "$kernel" ARCH=arm LLVM=1 M="$work" KCFLAGS=-mno-unaligned-access W=1 modules
install -m644 "$work/i2c-mn.ko" "$guest/lib/"
rustc --edition 2021 -Dwarnings -L "native=$repo/tools/lib" "$here/reference.rs" -o "$work/reference"
LD_LIBRARY_PATH="$repo/tools/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
    "$work/reference" "$avh" "$guest/i2c.ref"
rustc --edition 2021 --target armv7-unknown-linux-musleabihf -C linker=rust-lld \
    -C opt-level=s -C strip=symbols -C panic=abort -D warnings \
    "$here/lab.rs" -o "$guest/bin/i2c-test"
