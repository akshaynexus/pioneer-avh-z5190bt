#!/usr/bin/env bash
# Compare the unrelocated ARM module data with the exact AVH 8.11 originals.
set -euo pipefail
export LC_ALL=C
stock=$1/lib/modules/3.14.19/kernel/drivers/usb/gadget
ports=$2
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
# Runtime descriptor tests in lab.rs cover the corresponding enumerated ranges.
llvm-objcopy --dump-section .data="$work/iap" "$stock/usb_f_iap2.ko" "$work/copy.ko"
match() {
    local hex=$2
    [[ $(od -An -v -tx1 -j "$1" -N "$((${#hex}/2))" "$work/iap" | tr -d '[:space:]') == "$hex" ]] ||
        { echo "Stock iAP2 layout changed at $1" >&2; exit 1; }
}
match 8 0904000002fff00000
match 20 080b0001fff00000
match 28 07058002000000
match 40 07050002000000
match 52 07058002000200
match 64 07050002000200
echo 'AVH-USB stock descriptors, module parameter types and UAC2 defaults PASS'
