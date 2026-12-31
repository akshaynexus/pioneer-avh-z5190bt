#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-only
# Sourced by the display and driver tests. The caller owns a private work
# directory, validates the input image and removes it on exit.
gerda_vm_devices() {
    local dir=$1 input=$2 offset=$3 flash
    [[ -d $dir && -O $dir && ! -L $dir && -f $input && ! -L $input ]]
    case "$offset" in 0|0x225f400) ;; *) return 1 ;; esac
    # The emulator disk always spans the full root partition. The rest of
    # this disposable aperture is blank, including all bootloader sectors.
    [[ $(stat -c %s "$input") -ge $((offset+0x12ec000)) ]]
    flash=$(mktemp "$dir/gerda-nor.XXXXXXXX")
    truncate -s 64M "$flash"
    dd if="$input" of="$flash" bs=512 skip=$((offset/512)) count=$((0x12ec000/512)) \
       seek=$((0xb90000/512)) conv=notrunc status=none
    # Match the VExpress reset layout verified in board/check.sh. Boot
    # MPIDR 1 and leave CPU0 parked. The driver's stock bus is 16 bits.
    gerda_devices=(-device loader,cpu-num=0,addr=0x48000000
                   -device loader,cpu-num=1,addr=0x60000000
                   -global lan9118.mode_16bit=1
                   -drive "if=pflash,format=raw,file=$flash,readonly=on")
}
