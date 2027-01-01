#!/usr/bin/env bash
# Compare the unrelocated ARM module data with the exact AVH 8.11 originals.
set -euo pipefail
export LC_ALL=C
stock=$1/lib/modules/3.14.19/kernel/drivers/usb/gadget
ports=$2
echo "9b229a8563331fc6957e31b57d73b804807b6856d2fe8d02d91ca713b0799513  $stock/g_carplay.ko" | sha256sum -c --quiet -
echo "049708cdb5059257ee8585e1ed3fc9b6fe7dcf1603faf8bc72daf8cd010b3808  $stock/usb_f_iap2.ko" | sha256sum -c --quiet -
work=$(mktemp -d "${TMPDIR:-/tmp}/avh-usb-abi.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
extract() {
    local src=$1 dest=$2
    # Always name a distinct output ELF. Default in-place objcopy can rewrite inputs.
    llvm-objcopy --dump-section .data="$dest.data" "$src" "$work/copy.ko"
    llvm-objdump -t "$src" >"$dest.syms"
    strings -a "$src" | grep '^parmtype=' | sort >"$dest.params"
}

read_symbol() {
    local prefix=$1 name=$2 off len
    read -r off len < <(awk -v name="$name" '$3=="O" && $4==".data" && $NF==name {print $1, $5}' "$prefix.syms")
    dd if="$prefix.data" bs=1 skip="$((16#$off))" count="$((16#$len))" status=none
}

compare() {
    read_symbol "$work/original" "$1" >"$work/expected"
    read_symbol "$work/new" "$2" >"$work/actual"
    cmp "$work/expected" "$work/actual" || { echo "USB mismatch on $1" >&2; exit 1; }
}

for mod in g_carplay g_iap2; do
    extract "$stock/$mod.ko" "$work/original"
    extract "$ports/$mod.ko" "$work/new"
    diff -u "$work/original.params" "$work/new.params"
    compare device_desc avh_device
done
for param in {c,p}_{chmask,srate,ssize}; do
    compare "$param" "$param"
done
match() {
    local hex=$2
    [[ $(od -An -v -tx1 -j "$1" -N "$((${#hex}/2))" "$section" | tr -d '[:space:]') == "$hex" ]] ||
        { echo "Stock USB layout changed at $1" >&2; exit 1; }
}
# g_iap2.ko embeds UAC2. The active FS/HS lists each have 15 entries,
# ending with AS OUT, its class-specific endpoint and the NULL terminator.
# The IN templates in .data are absent from both relocation lists.
section=$work/original.data
match 196 020044ac000044ac00000000000080bb000080bb000000000000
match 420 08240a060107000008240a0501070000
match 612 07050009c00001
match 636 07050009c00004
match 712 000000002803000000000000
match 776 000000002803000000000000
llvm-readelf -r "$stock/g_iap2.ko" |
    awk '/^Relocation section/ {data = $3 == "\047.rel.data\047"}
         data && /_ep(in|out)_desc$/ {print $1, $NF}' >"$work/audio-endpoints"
diff -u <(printf '%s\n' '000002c8 fs_epout_desc' '00000308 hs_epout_desc') "$work/audio-endpoints"
# Runtime descriptor tests in lab.rs cover the corresponding enumerated ranges.
section=$work/iap
llvm-objcopy --dump-section .data="$section" "$stock/usb_f_iap2.ko" "$work/copy.ko"
match 8 0904000002fff00000
match 20 080b0001fff00000
match 28 07058002000000
match 40 07050002000000
match 52 07058002000200
match 64 07050002000200
# Legacy iap2_bind attaches the name at 0xb8 and an empty second slot.
match $((0xc0)) 0000000000000000
# iap2_poll checks the OUT queue at +44 for POLLOUT|POLLWRNORM (0x104)
# and the IN-free byte at +40 for POLLIN|POLLRDNORM (0x41).
llvm-objcopy --dump-section .text="$work/iap" "$stock/usb_f_iap2.ko" "$work/copy.ko"
match 84 2c0094e52c2084e22830d4e5020050e1410fa0130000a003000053e341008013
# Both IN completion and failed submission restore the free slot.
match $((0x2b4)) 01c0a0e3
match $((0x2c4)) 28c0c0e5
match $((0x5c4)) 0130a0e3
match $((0x5cc)) 2830c4e5
match $((0x904)) 0220a0e3
section=$work/ncm
llvm-objcopy --dump-section .data="$section" "$stock/usb_f_ncm.ko" "$work/copy.ko"
match 0 1c000300000800000400000004000000000c00000400000004000000
match $((0x70)) 0d240f0000000000ea05000000
match $((0xa8)) 07058003100020
match $((0xcc)) 07058003100009
match $((0x1e0)) 06241a000111
match $((0x1e8)) 0524001001
echo 'AVH-USB stock descriptors, poll masks, iAP2 IN recovery, NCM limits, module parameter types, UAC2 streams and rates PASS'
