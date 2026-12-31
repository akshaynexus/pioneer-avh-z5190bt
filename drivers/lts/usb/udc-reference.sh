#!/usr/bin/env bash
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
work=$1
stock=$2/lib/modules/3.14.19/kernel/drivers/usb/gadget/panasonic_udc.ko
audio=${stock%/*}/g_iap2.ko
echo "76974b6c577945347e6170a4deb98be6fb16cd8ec6068490cf20f89ba045081b  $stock" | sha256sum -c --quiet -
echo "24756cd23fd26e4f8b8fcb50c2cf6eedf2d8b89274940b5cddd0afc80209fca7  $audio" | sha256sum -c --quiet -
lib=$here/../../../tools/lib
ld.lld -m armelf -T "$here/udc.ld" --unresolved-symbols=ignore-all -o "$work/stock.elf" "$stock"
llvm-objcopy --dump-section .text="$work/text" --dump-section .rodata="$work/rodata" \
    --dump-section .data="$work/data" "$work/stock.elf" "$work/stock.copy"
ld.lld -m armelf -Ttext=0x100000 -Tdata=0x120000 --entry=0x100000 \
    --defsym=memcpy=0x1f0000 --unresolved-symbols=ignore-all -o "$work/audio.elf" "$audio"
llvm-objcopy --dump-section .text="$work/audio.text" --dump-section .data="$work/audio.data" \
    "$work/audio.elf" "$work/audio.copy"
rustc --edition 2021 -Dwarnings -L "$lib" "$here/udc-reference.rs" -o "$work/udc-reference"
LD_LIBRARY_PATH="$lib" "$work/udc-reference" "$work" > "$work/udc_vectors.h"
echo AVH-UDC-REFERENCE-PASS
