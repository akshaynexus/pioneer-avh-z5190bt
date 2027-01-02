#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-only
# Build the complete Linux 6 board image: a zImage with gerda-linux6-full
# appended, sized for stock Part 1's kernel field. It writes two files into
# OUT and touches no firmware. Run after board/check.sh, which supplies the
# derived device tree. UNTESTED ON HARDWARE.
set -euo pipefail
[[ $# == 3 ]] || { echo "Usage: $0 KERNEL-TREE BOARD-REPORT-DIR OUT" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../.." && pwd)
kernel=$(realpath "$1")
board=$(realpath "$2")
out=$(realpath -m "$3")
export LC_ALL=C
mkdir -p "$out"
work=$(mktemp -d "${TMPDIR:-/tmp}/avh-full.XXXXXXXX")
make=(make -s -j"${JOBS:-$(nproc)}" -C "$kernel" ARCH=arm LLVM=1 KBUILD_BUILD_USER=avh KBUILD_BUILD_HOST=lts
    KBUILD_BUILD_TIMESTAMP="2026-12-23 00:00:00 +0000" KBUILD_BUILD_VERSION=1)
# The ordinary kernel takes its tree from r2. Put that build back on exit.
cp "$kernel/.config" "$work/config"
restore() {
    local rc=$?
    trap - EXIT
    if ! cmp -s "$work/config" "$kernel/.config"; then
        cp "$work/config" "$kernel/.config"
        "${make[@]}" olddefconfig zImage || rc=1
        cmp "$work/config" "$kernel/.config" || rc=1
    fi
    rm -rf -- "$work"
    exit "$rc"
}
trap restore EXIT
grep -qx '# CONFIG_ARM_APPENDED_DTB is not set' "$work/config"
dtc=$kernel/scripts/dtc/dtc
echo "698724e53772ec8a1e7e095fd67d93c9a10f9c1f4b7b4696ed426f2b9a4e61aa  $board/gerda-linux6.dtb" | sha256sum -c --quiet -
cat "$board/gerda-linux6.dts" "$here/gerda-linux6-bench.dtsi" "$here/gerda-linux6-full.dtsi" > "$work/full.dts"
# Let the settings, pairing and log partitions accept writes. The kernel and
# rootfs partitions stay read-only either way.
if [[ ${AVH_DATA_WRITABLE:-0} == 1 ]]; then
    sed -i '/^\t\tbootargs = /s/";$/ gerda_nor.data_writable=1";/' "$work/full.dts"
    grep -q 'gerda_nor.data_writable=1";' "$work/full.dts"
fi
"$dtc" -q -b 1 -I dts -O dtb -o "$out/gerda-linux6-full.dtb" "$work/full.dts"
"$dtc" -q -I dtb -O dts "$out/gerda-linux6-full.dtb" > "$work/check.dts"
# Every device on, each memory user with its own reservation.
if grep -q 'status = "disabled"' "$work/check.dts"; then exit 1; fi
[[ $(grep -c 'status = "okay"' "$work/check.dts") == 11 ]]
[[ $(grep -c 'memory-region = ' "$work/check.dts") == 4 && $(grep -c 'no-map;' "$work/check.dts") == 4 ]]
for port in '9c00a000 0x7f' '9c03a000 0x84'; do
    read -r base spi <<< "$port"
    awk -v base="$base" -v spi="$spi" '
        $0 ~ "usb@" base " \\{" { on = 1 }
        on && $0 ~ "reg = <0x" base " 0x200>;" { reg = 1 }
        on && $0 ~ "interrupts = <0x00 " spi " 0x04>;" { irq = 1 }
        on && /};/ { on = 0 }
        END { exit !(reg && irq) }' "$work/check.dts"
done
"$kernel/scripts/config" --file "$kernel/.config" -e ARM_APPENDED_DTB -d ARM_ATAG_DTB_COMPAT
"${make[@]}" olddefconfig zImage
grep -qx CONFIG_ARM_APPENDED_DTB=y "$kernel/.config"
grep -qx '# CONFIG_ARM_ATAG_DTB_COMPAT is not set' "$kernel/.config"
cat "$kernel/arch/arm/boot/zImage" "$out/gerda-linux6-full.dtb" > "$out/zImage-full"
limit=$((0x225ea00 - 0x1f02c00))
bytes=$(stat -c %s "$out/zImage-full")
echo "zImage_full_bytes=$bytes stock_slot_bytes=$limit remaining_bytes=$((limit - bytes))"
((bytes <= limit)) || { echo 'The full image exceeds the stock kernel slot' >&2; exit 1; }
# The appended tree must win over the one the boot loader passes in r2. Boot
# the VM's own Gerda tree that way while QEMU passes the plain CoreTile tree.
export LD_LIBRARY_PATH="$repo/tools/qemu/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
PATH=$repo/tools/qemu:$PATH
source "$here/vm.sh"
gerda_vm_devices "$work" "$repo/firmware/CVJ2791-G.avh" 0x225f400
args='console=ttyAMA0 root=/dev/mtdblock1 ro init=/bin/sh rootfstype=squashfs noinitrd rootwait panic=1 -- -c "export PATH=/bin; mount -t proc proc /proc; cat /proc/device-tree/model /proc/mounts; echo; echo AVH-GERDA-APPENDED-PASS; poweroff -f"'
"$dtc" -q -I dtb -O dts "$board/gerda-vm.dtb" > "$work/vm.dts"
BOOTARGS=${args//\"/\\\"} awk '
    /^\tchosen \{/ { print; printf "\t\tbootargs = \"%s\";\n", ENVIRON["BOOTARGS"]; next }
    /^\t\tbootargs = / { next }
    { print }' "$work/vm.dts" > "$work/appended.dts"
"$dtc" -q -b 1 -I dts -O dtb "$work/appended.dts" -o "$work/appended.dtb"
cat "$kernel/arch/arm/boot/zImage" "$work/appended.dtb" > "$work/zImage"
timeout 60 qemu-system-arm -M vexpress-a9 -cpu cortex-a9 -smp 2 -m 256M -no-reboot -audio none \
    -display none -monitor none -nic none "${gerda_devices[@]}" -serial "file:$work/console" \
    -kernel "$work/zImage" -dtb "$kernel/arch/arm/boot/dts/arm/vexpress-v2p-ca9.dtb" \
    -append 'the boot loader tree was used' </dev/null || true
tr -d '\r\000' < "$work/console" > "$out/appended.log"
grep -Fxq AVH-GERDA-APPENDED-PASS "$out/appended.log" &&
    grep -Fq 'Gerda-C boot test on VExpress' "$out/appended.log" &&
    ! grep -Fq 'the boot loader tree was used' "$out/appended.log" || { tail -n 40 "$out/appended.log"; exit 1; }
echo AVH-GERDA-FULL-IMAGE-PASS
