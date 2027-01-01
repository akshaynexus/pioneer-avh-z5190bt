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
lab_flags=()
cp "$here"/{Kbuild,usb_f_iap2.c,g_carplay.c,g_iap2.c,avh_composite.h,avh_iap2.h} "$work/"
cp "$here"/{panasonic.h,panasonic_seq.h,panasonic_core.c,panasonic_hw.c} "$work/"
if [[ $# == 3 ]]; then
    cp "$here/panasonic_lab.c" "$work/"
    bash "$here/udc-reference.sh" "$work" "$3"
fi
make -s -j"${JOBS:-$(nproc)}" -C "$kernel" ARCH=arm LLVM=1 M="$work" KCFLAGS=-mno-unaligned-access W=1 modules
# Inspect every ARM object as well as the linked modules. A combined
# attribute alone can hide a permissive input object.
llvm-readelf -A "$work"/*.o "$work"/*.ko | awk '
    /^File: / { name = $0; files++ }
    /CPU_unaligned_access/ {
        tags++
        if (getline <= 0 || !/Not Permitted/) {
            print "Unexpected ARM alignment in " name > "/dev/stderr"
            bad = 1
        }
    }
    END { exit (bad || !files || tags != files) }
'
if [[ $# == 3 ]]; then
    bash "$here/check-stock.sh" "$3" "$work"
fi
mkdir -p "$root/lib" "$root/bin"
install -m644 "$work"/{usb_f_iap2,g_carplay,g_iap2,panasonic_udc}.ko "$root/lib/"
if [[ $# == 3 ]]; then
    export AVH_IAP2_PACKETS="$work/iap.rs"
    export AVH_NCM_REQUESTS="$work/ncm.rs"
    export AVH_NCM_ERRORS="$work/ncm-errors.rs"
    export AVH_UAC2_CLOCKS="$work/clocks.rs"
    lab_flags+=(--cfg panasonic)
fi
rustc --edition 2021 --target armv7-unknown-linux-musleabihf -C linker=rust-lld \
    -C opt-level=s -C strip=symbols -C panic=abort -D warnings \
    "${lab_flags[@]}" "$here/lab.rs" -o "$root/bin/avh-usb-lab"
