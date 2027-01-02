#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-only
# Boot a staged rootfs on the emulated Gerda board from its NOR partition.
# Runs the new /init up to its exec, the unchanged 8.11 data script and the
# module, USB power and GPIO commands that 8.11 programs issue. No stock
# service starts here and no host device is used.
set -euo pipefail
[[ $# == 4 ]] || { echo "Usage: $0 STAGED-DIR KERNEL-TREE BOARD-REPORT-DIR OUT" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../.." && pwd)
staged=$(realpath "$1") kernel=$(realpath "$2") board=$(realpath "$3") out=$(realpath -m "$4")
mkdir -p "$out"
work=$(mktemp -d "${TMPDIR:-/tmp}/avh-rootfs.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
export PATH="$repo/tools/bin:$repo/tools/qemu:$PATH"
export LD_LIBRARY_PATH="$repo/tools/lib:$repo/tools/qemu/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
mksquashfs "$staged" "$work/root.sqfs" -noappend -no-xattrs -all-root -comp xz -Xdict-size 131072 \
    -b 131072 -processors "${JOBS:-$(nproc)}" -no-progress >/dev/null
bytes=$(stat -c %s "$work/root.sqfs")
# The image must fit where the 8.11 root filesystem was, not just in the
# larger partition, because the package has no spare room after it.
echo "rootfs_bytes=$bytes stock_bytes=$((0x12ec000)) remaining_bytes=$((0x12ec000 - bytes))" | tee "$out/size.txt"
((bytes <= 0x12ec000))
truncate -s 64M "$work/flash"
dd if="$work/root.sqfs" of="$work/flash" bs=64K seek=$((0xb90000 / 65536)) conv=notrunc status=none
# The staged image is the real root, as on the board, so the kernel finds
# its modprobe and firmware there. The test travels in the unused log
# partition of this disposable flash.
mkdir "$work/test"
cp "$here/guest-test.sh" "$kernel/drivers/usb/gadget/udc/dummy_hcd.ko" "$work/test/"
llvm-strip --strip-debug "$work/test/dummy_hcd.ko"
tar -C "$work/test" --format=ustar --owner=0 --group=0 -cf "$work/test.tar" .
(($(stat -c %s "$work/test.tar") <= 0x100000))
dd if="$work/test.tar" of="$work/flash" bs=64K seek=$((0x3af0000 / 65536)) conv=notrunc status=none
args='console=ttyAMA0 loglevel=4 maxcpus=2 root=/dev/mtdblock1 ro rootfstype=squashfs noinitrd rootwait panic=1'
# The lab backends of the same modules. The physical ones refuse VExpress.
args+=' iscdrv.vm=1 vpu.vm=1 gerda_pcm.vm=1 i2c_mn.vm=1'
args+=' init=/bin/sh -- -c "export PATH=/sbin:/bin:/usr/sbin:/usr/bin; mount -t proc proc /proc; mount -t tmpfs tmpfs /tmp; tar -xf /dev/mtdblock3 -C /tmp; exec sh /tmp/guest-test.sh"'
timeout 100 qemu-system-arm -M vexpress-a9 -cpu cortex-a9 -smp 2 -m 256M -display none -monitor none \
    -no-reboot -audio none -nic hubport,hubid=0,model=lan9118,mac=02:00:00:00:00:01 \
    -device loader,cpu-num=0,addr=0x48000000 -device loader,cpu-num=1,addr=0x60000000 \
    -global lan9118.mode_16bit=1 -drive "if=pflash,format=raw,file=$work/flash,readonly=on" \
    -kernel "$kernel/arch/arm/boot/zImage" -dtb "$board/gerda-vm.dtb" \
    -append "$args" -serial "file:$work/console" </dev/null || true
tr -d '\r\000' < "$work/console" > "$out/rootfs.log"
for marker in INIT MODULES DATA-READONLY DATA-EXT4 HUB ROOTFS; do
    grep -Fxq "AVH-LTS-$marker-PASS" "$out/rootfs.log" || { tail -n 45 "$out/rootfs.log"; exit 1; }
done
if grep -Eq 'AVH-LTS-FAIL|Kernel panic|BUG:|Oops:|WARNING: CPU:|Unknown symbol|failed to load regulatory.db' "$out/rootfs.log"; then
    grep -En 'AVH-LTS-FAIL|Kernel panic|BUG:|Oops:|WARNING: CPU:|Unknown symbol|regulatory.db' "$out/rootfs.log"
    exit 1
fi
grep -E '^AVH-.*-PASS$' "$out/rootfs.log"
