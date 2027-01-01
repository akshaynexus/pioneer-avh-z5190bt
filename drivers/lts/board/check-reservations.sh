#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-only
# Exercise invalid reservations in two CPU1 boots. Refuse malformed windows
# before publishing any device, IRQ or test peer.
set -euo pipefail
[[ $# == 3 ]] || exit 2
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../.." && pwd)
kernel=$(realpath "$1")
out=$(realpath "$2")
guest=$(realpath "$3")
work=$(mktemp -d "${TMPDIR:-/tmp}/avh-test-pool.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
dtc=$kernel/scripts/dtc/dtc
"$dtc" -q -I dtb -O dts "$out/board/gerda-vm.dtb" > "$work/vm.dts"
[[ $(grep -Fc 'reg = <0x6a400000 0x4000>;' "$work/vm.dts") == 1 ]]
[[ $(grep -Fc 'reg = <0x6a800000 0x300000>;' "$work/vm.dts") == 1 ]]
sed -e 's/reg = <0x6a400000 0x4000>;/reg = <0x6a400000 0x3000>;/' \
    -e 's/reg = <0x6a800000 0x300000>;/reg = <0x6a800000 0x2ff000>;/' \
    "$work/vm.dts" > "$work/truncated.dts"
"$dtc" -q -b 1 -I dts -O dtb "$work/truncated.dts" -o "$work/truncated.dtb"
[[ $(grep -Fc 'reg = <0x6a000000 0x400000>;' "$work/vm.dts") == 1 ]]
sed 's/reg = <0x6a000000 0x400000>;/reg = <0x6a000000 0x3ff000>;/' \
    "$work/vm.dts" > "$work/short.dts"
"$dtc" -q -b 1 -I dts -O dtb "$work/short.dts" -o "$work/short.dtb"
root=$work/root
mkdir -p "$root"/{bin,lib,dev,proc,sys,tmp}
cp "$guest/bin/busybox" "$root/bin/"
ln -s busybox "$root/bin/sh"
cp "$guest/lib/"{libc.so.6,ld-linux-armhf.so.3} "$root/lib/"
cp "$guest/lib/"{iscdrv,snd-pcm,gerda_pcm,vpu}.ko "$root/lib/"
cat > "$root/init" <<'INIT'
#!/bin/sh
set -eu
export PATH=/bin
busybox mount -t devtmpfs devtmpfs /dev
exec </dev/console >/dev/console 2>&1
trap 'echo AVH-PCM-GUARD-FAIL; busybox poweroff -f' EXIT
busybox mount -t proc proc /proc
busybox mount -t sysfs sysfs /sys
busybox grep -q 'Gerda-C boot test on VExpress' /proc/device-tree/model
[ /sys/devices/system/cpu/cpu0/of_node -ef /proc/device-tree/cpus/cpu@1 ]
if busybox grep -qw avh_test_truncated=1 /proc/cmdline; then
    for driver in iscdrv vpu; do
        if busybox insmod "/lib/$driver.ko" vm=1 2>/tmp/error; then exit 1; fi
        busybox grep -q 'Invalid argument' /tmp/error
        [ ! -e "/sys/module/$driver" ]
    done
    [ ! -e /dev/isc ] && [ ! -e /dev/vpu ] || exit 1
    if busybox grep -Eq 'gerda-(isc|vpu)-' /proc/iomem; then exit 1; fi
    if busybox grep -Eq 'isc-notify-vm|avh-vpu-vm' /proc/interrupts; then exit 1; fi
    echo AVH-ISC-VPU-GUARD-PASS
    trap - EXIT
    busybox poweroff -f
    exit 0
fi
busybox insmod /lib/iscdrv.ko vm=1
busybox insmod /lib/snd-pcm.ko
if busybox insmod /lib/gerda_pcm.ko vm=1 2>/tmp/error; then exit 1; fi
busybox grep -q 'Invalid argument' /tmp/error
[ ! -e /dev/gerda-peer0 ]
[ ! -e /sys/class/sound/card0 ]
[ ! -e /sys/devices/gerda-pcm ]
if busybox grep -q gerda-pcm /proc/iomem; then exit 1; fi
echo AVH-PCM-GUARD-PASS
trap - EXIT
busybox poweroff -f
INIT
chmod +x "$root/init"
(cd "$root" && find . -print0 | LC_ALL=C sort -z | cpio --quiet -o --null -H newc --owner 0:0) > "$work/init.cpio"
export LD_LIBRARY_PATH="$repo/tools/qemu/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
source "$here/vm.sh"
gerda_vm_devices "$work" "$repo/firmware/CVJ2791-G.avh" 0x225f400
test_pool() {
    local log="$out/board/$1-guard.log"
    timeout 80 qemu-system-arm -M vexpress-a9 -cpu cortex-a9 -smp 2 -m 256M \
        -display none -serial stdio -monitor none -no-reboot -audio none \
        -nic hubport,hubid=0,model=lan9118,mac=02:00:00:00:00:01 \
        "${gerda_devices[@]}" -kernel "$out/zImage" -dtb "$work/$2.dtb" -initrd "$work/init.cpio" \
        -append "console=ttyAMA0 loglevel=4 maxcpus=2 rdinit=/init LD_LIBRARY_PATH=/lib panic=1 avh_lts_vm=1 avh_gerda_vm=1 avh_test_truncated=$3" \
        </dev/null 2>&1 | tr -d '\r\000' | tee "$log"
    # Poweroff can cut the marker's newline and append a kernel message to it.
    grep -Eq "^$4(reboot:.*)?\$" "$log"
    if grep -Eq 'AVH-PCM-GUARD-FAIL|Kernel panic|BUG:|Oops:|WARNING: CPU:|Unknown symbol|invalid module format' "$log"; then exit 1; fi
}
test_pool pcm short 0 AVH-PCM-GUARD-PASS
test_pool isc-vpu truncated 1 AVH-ISC-VPU-GUARD-PASS
