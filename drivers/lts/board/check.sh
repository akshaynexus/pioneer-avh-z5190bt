#!/usr/bin/env bash
# Run against a fully built disposable ARM kernel from integrate.sh.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../.." && pwd)
kernel=$(realpath "${1:?kernel path}")
avh=$(realpath "${2:?stock 8.11 AVH path}")
out=$(realpath -m "${3:?board report directory}")
export LC_ALL=C
mkdir -p "$out"
work=$(mktemp -d "${TMPDIR:-/tmp}/avh-board.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
[[ -f $avh ]]
echo "f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269  $avh" | sha256sum -c --quiet -
for opt in GPIOLIB HAVE_ARM_TWD HIGH_RES_TIMERS SERIAL_CORE ARM_GIC COMMON_CLK TIMER_OF MTD_OF_PARTS MTD_BLOCK SERIAL_8250 SERIAL_8250_CONSOLE SQUASHFS SQUASHFS_ZLIB; do
    grep -qx "CONFIG_$opt=y" "$kernel/.config" || { echo "Missing CONFIG_$opt"; exit 1; }
done
for name in mn_nor_probe gerda_cycles gerda_program mn_in mn_out sio_enable sio_disable sio_divisor sio_configure gerda_gpio_direction gerda_gpio_sample gerda_gpio_mode gerda_gpio_write; do
    grep -Eq " [tT] $name$" "$kernel/System.map" || { echo "Missing board code: $name"; exit 1; }
done
if grep -qx CONFIG_AVH_GERDA_DMA_ALIGN=y "$kernel/.config"; then
    grep -qx CONFIG_ARM_L1_CACHE_SHIFT=7 "$kernel/.config"
    grep -Eq " [tT] gerda_l2_init$" "$kernel/System.map"
fi
export PATH="$repo/tools/bin:$repo/tools/qemu:$PATH"
export LD_LIBRARY_PATH="$repo/tools/lib:$repo/tools/qemu/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
dtc=$kernel/scripts/dtc/dtc
# FDT totalsize 0x9d8 excludes the 40 bytes of padding before SquashFS.
dd if="$avh" iflag=skip_bytes,count_bytes skip=$((0x225ea00)) count=$((0x9d8)) status=none of="$work/original.dtb"
"$dtc" -q -I dtb -O dts -o "$out/gerda.dts" "$work/original.dtb"
"$dtc" -q -b 0 -I dts -O dtb -o "$out/gerda.dtb" "$out/gerda.dts"
cmp "$work/original.dtb" "$out/gerda.dtb"
echo "a21e102a0c2c3cff92ff583285f8be8d08fb0e55d56af13eac891c264f1f8774  $out/gerda.dtb" | sha256sum -c --quiet -
echo AVH-GERDA-DTB-PASS
rustc -O --edition 2021 -L "native=$repo/tools/lib" "$here/registers.rs" -o "$work/registers"
"$work/registers" "$kernel" "$avh" | tee "$out/registers.log"
# Emulate only the external NOR window on VExpress. Keep both real DTBs intact.
"$dtc" -q -I dtb -O dts "$kernel/arch/arm/boot/dts/arm/vexpress-v2p-ca9.dtb" > "$work/ve.dts"
sed -n '/^\s*mn_nor@1 {/,/^\s\{1\}};/p' "$out/gerda.dts" > "$work/window.dts"
grep -q 'label = "rootfs"' "$work/window.dts"
sed -e '/compatible = "arm,vexpress,v2p-ca9", "arm,vexpress";/s/;$/, "panasonic,gerdac-hwe";/' \
    -e '/^[[:space:]]*\(flash\|psram\)@[02],00000000 {/a\
                status = "disabled";
' -e '/^[[:space:]]*cpu@[23] {/,/^[[:space:]]*};/d' -e '$d' "$work/ve.dts" > "$work/test.dts"
cat "$work/window.dts" >> "$work/test.dts"
echo '};' >> "$work/test.dts"
"$dtc" -q -I dts -O dtb "$work/test.dts" -o "$work/test.dtb"
# Build a private read-only pflash disk. No access to a host block device.
truncate -s 64M "$work/flash"
dd if="$avh" bs=512 skip=$((0x225f400/512)) count=$((0x12ec000/512)) seek=$((0xb90000/512)) \
    status=none conv=notrunc of="$work/flash"
unsquashfs -no-progress -processors 1 -o $((0x225f400)) -d "$work/root" "$avh" \
    bin/busybox lib/ld-2.19-2014.04.so lib/libc-2.19-2014.04.so >/dev/null
cd "$work/root"
ln -s ld-2.19-2014.04.so lib/ld-linux-armhf.so.3
ln -s libc-2.19-2014.04.so lib/libc.so.6
ln -s busybox bin/sh
mkdir -p dev proc sys mnt
cat > init <<'INIT'
#!/bin/sh
set -eu
export PATH=/bin
busybox mount -t devtmpfs devtmpfs /dev
exec </dev/console >/dev/console 2>&1
busybox mount -t proc proc /proc
busybox mount -t sysfs sysfs /sys
busybox cat /proc/mtd
i=0
for name in kernel rootfs data log RWtest header image; do
    [ "$(busybox cat /sys/class/mtd/mtd$i/name)" = "$name" ]
    [ "$(busybox cat /sys/class/block/mtdblock$i/ro)" = 1 ]
    i=$((i + 1))
done
busybox mount -o ro -t squashfs /dev/mtdblock1 /mnt
/mnt/bin/busybox cmp /bin/busybox /mnt/bin/busybox
[ -f /mnt/usr/lib/libisc.so ]
echo AVH-GERDA-ROM-PASS
busybox poweroff -f
INIT
chmod +x init
find . -print0 | cpio --null --quiet -H newc -o --owner=0:0 | gzip -n > ../root.gz
cd "$work"
timeout 60 qemu-system-arm -M vexpress-a9 -cpu cortex-a9 -smp 2 -m 256M \
    -monitor none -serial stdio -nic none -no-reboot -audio none -display none \
    -kernel "$kernel/arch/arm/boot/zImage" -dtb test.dtb -initrd root.gz \
    -append 'console=ttyAMA0 rdinit=/init LD_LIBRARY_PATH=/lib panic=1' \
    -drive if=pflash,format=raw,file=flash,readonly=on 2>&1 | tr -d '\r\000' > "$out/rom.log"
if ! grep -Fxq AVH-GERDA-ROM-PASS "$out/rom.log" || grep -Eq 'Kernel panic|BUG:|Oops:|WARNING: CPU:' "$out/rom.log"; then
    tail -n 40 "$out/rom.log"
    exit 1
fi
echo AVH-GERDA-ROM-PASS
