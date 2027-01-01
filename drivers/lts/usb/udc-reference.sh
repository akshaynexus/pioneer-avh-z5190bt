#!/usr/bin/env bash
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
work=$1
stock=$2/lib/modules/3.14.19/kernel/drivers/usb/gadget/panasonic_udc.ko
audio=${stock%/*}/g_iap2.ko
echo "76974b6c577945347e6170a4deb98be6fb16cd8ec6068490cf20f89ba045081b  $stock" | sha256sum -c --quiet -
echo "24756cd23fd26e4f8b8fcb50c2cf6eedf2d8b89274940b5cddd0afc80209fca7  $audio" | sha256sum -c --quiet -
ncm=${stock%/*}/usb_f_ncm.ko
echo "a2bb3121e087defb492676f33346ec785840e4b2471fcd9b91c2921bca9e11f3  $ncm" | sha256sum -c --quiet -
iap=${stock%/*}/usb_f_iap2.ko
echo "049708cdb5059257ee8585e1ed3fc9b6fe7dcf1603faf8bc72daf8cd010b3808  $iap" | sha256sum -c --quiet -
ld.lld -m armelf -Ttext=0x100000 -Tdata=0x120000 --entry=0x100000 \
    --defsym=kmalloc_caches=0x210000 --defsym=kmem_cache_alloc=0x1f0004 \
    --defsym=__copy_to_user=0x1f0008 --defsym=__wake_up=0x1f000c \
    --defsym=_raw_spin_lock_irqsave=0x1f0000 --defsym=_raw_spin_unlock_irqrestore=0x1f0000 \
    --defsym=mutex_lock=0x1f0000 --defsym=mutex_unlock=0x1f0000 --defsym=kfree=0x1f0000 \
    --unresolved-symbols=ignore-all -o "$work/iap.elf" "$iap"
llvm-objcopy --dump-section .text="$work/iap.text" "$work/iap.elf" "$work/iap.copy"
ld.lld -m armelf -Ttext=0x100000 -Tdata=0x120000 --entry=0x100000 \
    --section-start=__verbose=0x130000 --defsym=memcpy=0x1f0000 \
    --unresolved-symbols=ignore-all -o "$work/ncm.elf" "$ncm"
llvm-objcopy --dump-section .text="$work/ncm.text" --dump-section .data="$work/ncm.data" \
    "$work/ncm.elf" "$work/ncm.copy"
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
cc -std=c11 -Wall -Wextra -Werror -O2 -I"$work" "$here/board-test.c" -o "$work/board-test"
"$work/board-test"
cc -std=c11 -Wall -Wextra -Werror -O2 "$here/shared-test.c" -o "$work/shared-test"
"$work/shared-test"
echo AVH-UDC-REFERENCE-PASS
