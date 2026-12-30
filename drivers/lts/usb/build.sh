#!/usr/bin/env bash
# Build a private ARM initramfs payload. No install on the build machine.
set -euo pipefail
[[ $# == 2 || $# == 3 ]] || { echo "Usage: $0 GUEST-ROOT KERNEL-TREE [STOCK-ROOT]" >&2; exit 2; }
root=$(realpath "$1")
kernel=$(realpath "$2")
[[ $root != / && -e $kernel/include/config/kernel.release ]]
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/avh-usb.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
cp "$here"/{Kbuild,usb_f_iap2.c,g_carplay.c,g_iap2.c,avh_composite.h} "$work/"
if [[ $# == 3 ]]; then
    cp "$here"/{panasonic.h,panasonic_core.c,panasonic_lab.c} "$work/"
    bash "$here/udc-reference.sh" "$work" "$3"
fi
make -s -C "$kernel" ARCH=arm LLVM=1 M="$work" modules
if [[ $# == 3 ]]; then
    bash "$here/check-stock.sh" "$3" "$work"
fi
mkdir -p "$root/lib" "$root/bin"
install -m644 "$work"/{usb_f_iap2,g_carplay,g_iap2}.ko "$root/lib/"
if [[ $# == 3 ]]; then
    install -m644 "$work/panasonic_udc.ko" "$root/lib/"
fi
rustc --edition 2021 --target armv7-unknown-linux-musleabihf -C linker=rust-lld \
    -C opt-level=s -C strip=symbols -C panic=abort -D warnings \
    "$here/lab.rs" -o "$root/bin/avh-usb-lab"
