#!/usr/bin/env bash
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
work=$1
stock=$2/lib/modules/3.14.19/kernel/drivers/usb/gadget/panasonic_udc.ko
echo "76974b6c577945347e6170a4deb98be6fb16cd8ec6068490cf20f89ba045081b  $stock" | sha256sum -c --quiet -
lib=$here/../../../tools/lib
ld.lld -m armelf -T "$here/udc.ld" --unresolved-symbols=ignore-all -o "$work/stock.elf" "$stock"
llvm-objcopy --dump-section .text="$work/text" --dump-section .rodata="$work/rodata" \
    --dump-section .data="$work/data" "$work/stock.elf" "$work/stock.copy"
rustc --edition 2021 -Dwarnings -L "$lib" "$here/udc-reference.rs" -o "$work/udc-reference"
LD_LIBRARY_PATH="$lib" "$work/udc-reference" "$work" > "$work/udc_vectors.h"
echo AVH-UDC-REFERENCE-PASS
