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
for opt in USE_OF OF_EARLY_FLATTREE OF_ADDRESS OF_IRQ OF_RESERVED_MEM ARM_PATCH_PHYS_VIRT AUTO_ZRELADDR \
    CMDLINE_FROM_BOOTLOADER GPIOLIB GPIO_CDEV GPIO_SYSFS_LEGACY HAVE_ARM_TWD HIGH_RES_TIMERS SERIAL_CORE \
    ARM_GIC COMMON_CLK TIMER_OF MTD_OF_PARTS MTD_BLOCK SERIAL_8250 SERIAL_8250_CONSOLE \
    SQUASHFS SQUASHFS_ZLIB MODULE_UNLOAD PACKET; do
    grep -qx "CONFIG_$opt=y" "$kernel/.config" || { echo "Missing CONFIG_$opt"; exit 1; }
done
grep -qx CONFIG_SMSC911X=m "$kernel/.config"
grep -qx '# CONFIG_ARM_APPENDED_DTB is not set' "$kernel/.config"
for name in mn_nor_probe mn_nor_geometry gerda_cycles gerda_program mn_in mn_out sio_enable \
    sio_disable sio_divisor sio_configure sio_status_masks sio_cts_blocked gerda_gpio_direction \
    gerda_boot_pins gerda_backup_off gerda_backup_irq gerda_gpio_sample gerda_gpio_mode gerda_gpio_write gerda_gpio_banks gerda_smsc_translate gerda_timer_init \
    twd_local_timer_of_register gic_irq_domain_translate gerda_nor_setup gerda_nor_program \
    gerda_nor_erase_range; do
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
# Produce a separate Linux 6 tree. The pinned source duplicates every
# phandle under its legacy name. Keep the standard phandles and numbers,
# spelling references symbolically so dtc validates the clock providers.
{
    sed -e '/^[[:space:]]*linux,phandle = /d' \
        -e 's/memory@0xa6000000 {/memory@a6000000 {/' \
        -e 's!clocks = <0x02>;!clocks = <\&{/clocks/aclk}>;!' \
        -e 's!clocks = <0x03>;!clocks = <\&{/clocks/pclk}>;!' \
        -e 's!interrupt-parent = <0x01>;!interrupt-parent = <\&{/interrupt-controller@60001000}>;!' \
        "$out/gerda.dts"
    cat "$here/gerda-linux6.dtsi"
} > "$out/gerda-linux6.dts"
# Match the derived header's boot CPU to the only CPU node (reg = <1>).
"$dtc" -b 1 -I dts -O dtb -o "$out/gerda-linux6.dtb" "$out/gerda-linux6.dts"
echo "698724e53772ec8a1e7e095fd67d93c9a10f9c1f4b7b4696ed426f2b9a4e61aa  $out/gerda-linux6.dtb" | sha256sum -c --quiet -
# Also build the minimal Entry-1 bring-up DTB and verify it fits stock's 2,560-byte FDT slot.
{
    sed -e '/^[[:space:]]*linux,phandle = /d' \
        -e 's/memory@0xa6000000 {/memory@a6000000 {/' \
        -e 's!clocks = <0x02>;!clocks = <\&{/clocks/aclk}>;!' \
        -e 's!clocks = <0x03>;!clocks = <\&{/clocks/pclk}>;!' \
        -e 's!interrupt-parent = <0x01>;!interrupt-parent = <\&{/interrupt-controller@60001000}>;!' \
        "$out/gerda.dts"
    cat "$here/gerda-linux6-min.dtsi"
} > "$out/gerda-linux6-min.dts"
"$dtc" -b 1 -I dts -O dtb -o "$out/gerda-linux6-min.dtb" "$out/gerda-linux6-min.dts"
(( $(wc -c < "$out/gerda-linux6-min.dtb") <= 2560 ))
# Check the newly described resources stay off. No invented clock provider
# or RAM reservation may make the physical MMIO drivers eligible to bind.
"$dtc" -I dtb -O dts "$out/gerda-linux6.dtb" | awk '
    /(^|[[:space:]])(i2c@9c059100|gerda-pcm|gerda-isc-memory|usb@9c009000|usb@9c039000|isc@60400000|vpu@9c170000|gpio@9c016000|ethernet@9c041804) \{/ {
        active=1; node=$1; n++
    }
    active && /status = "disabled";/ { off++ }
    active && /memory-region =|clocks =/ { bad=1 }
    active && node=="gerda-pcm" && /reg =/ { bad=1 }
    active && /interrupts =/ { interrupts++ }
    active && /};/ { active=0 }
    END { if (n != 9 || off != n || interrupts != 7 || bad) exit 1 }'
# The ELF symbol value retains the Thumb bit even for the decompressor,
# whose instruction set may differ from the inner kernel.
entry=$(llvm-readelf -s "$kernel/arch/arm/boot/compressed/vmlinux" |
    awk '$4=="FUNC" && $8=="fdt_check_mem_start" {print $2}')
[[ $entry =~ ^[[:xdigit:]]{8}$ ]]
rustc -O --edition 2021 -L "native=$repo/tools/lib" "$here/registers.rs" -o "$work/registers"
"$work/registers" "$kernel" "$avh" "$out/gerda-linux6.dtb" "$entry" "$out/gerda-linux6-min.dtb" | tee "$out/registers.log"
# Program and erase are compared on a register model. No flash is written.
rustc -O --edition 2021 -Dwarnings -L "native=$repo/tools/lib" "$here/nor-reference.rs" -o "$work/nor-reference"
"$work/nor-reference" "$avh" "$kernel/drivers/avh-gerda/gerda-nor.o" | tee "$out/nor.log"
# The Ethernet bridge operations live inside the private SMSC driver.
rustc -O --edition 2021 -Dwarnings -L "native=$repo/tools/lib" "$here/smsc-reference.rs" -o "$work/smsc-reference"
"$work/smsc-reference" "$avh" "$kernel/drivers/net/ethernet/smsc/smsc911x.o" | tee "$out/smsc.log"
# The stock EHCI module carries the board's USB host power-up. Run it beside
# the port's built-in controls and its glue in ehci-hcd.ko.
host=lib/modules/3.14.19/kernel/drivers/usb/host/ehci-hcd.ko
unsquashfs -no-progress -processors 1 -o $((0x225f400)) -d "$work/host" "$avh" "$host" >/dev/null
echo "589c00e2d043162ae582ab8961fec61cb4bb612b70224782f2dff042210f35ee  $work/host/$host" | sha256sum -c --quiet -
rustc -O --edition 2021 -Dwarnings -L "native=$repo/tools/lib" "$here/../usb/ehci-reference.rs" -o "$work/ehci-reference"
"$work/ehci-reference" "$work/host/$host" "$kernel/drivers/avh-gerda/gerda-controls.o" \
    "$kernel/drivers/usb/host/ehci-hcd.o" | tee "$out/ehci.log"
# Use VExpress's LAN9118 address and interrupt with the Gerda board setup.
# No host network, and no changes to either input DTB.
rustc --edition 2021 -Dwarnings "$here/ethernet.rs" -o "$work/ethernet"
dtbs=$kernel/arch/arm/boot/dts/arm
ve_dtb=$dtbs/avh-vexpress-v2p-ca9.dtb
# A standalone upstream build may only have the original CoreTile DTB.
if [[ ! -e $ve_dtb ]]; then
    ve_dtb=$dtbs/vexpress-v2p-ca9.dtb
fi
"$dtc" -q -I dtb -O dts "$ve_dtb" > "$work/ve.dts"
sed -n '/^\s*mn_nor@1 {/,/^\s\{1\}};/p' "$out/gerda-linux6.dts" > "$work/window.dts"
grep -q 'label = "rootfs"' "$work/window.dts"
sed -e '/compatible = "arm,vexpress,v2p-ca9", "arm,vexpress";/s/;$/, "panasonic,gerdac-hwe";/' \
    -e '/ethernet@3,02000000 {/,/};/ {
        s/"smsc,lan9118", "smsc,lan9115"/"pioneer,gerda-smsc911x-vm"/
        /phy-mode\|reg-io-width\|smsc,irq-/d
    }' \
    -e '/^[[:space:]]*\(flash\|psram\)@[02],00000000 {/a\
                status = "disabled";
' -e '/^[[:space:]]*cpu@[23] {/,/^[[:space:]]*};/d' -e '$d' "$work/ve.dts" > "$work/test.dts"
cat "$work/window.dts" >> "$work/test.dts"
# The VExpress PSRAM device is disabled above. Leave the first SRAM page
# to QEMU's smpboot code and use three separate pages for synthetic banks.
cat >>"$work/test.dts" <<'DTS'
	gpio@48003000 {
		compatible = "pioneer,gerda-gpio-vm";
		reg = <0x48003000 0xa0>, <0x48003108 4>;
		/* An unused VExpress SPI for the backup-off handler. */
		interrupts = <0 58 1>;
		gpio-controller;
		#gpio-cells = <2>;
	};
	gerda_pclk: gerda-pclk {
		compatible = "fixed-clock";
		clock-frequency = <100000000>;
		#clock-cells = <0>;
	};
	serial@48001000 {
		compatible = "pioneer,gerda-uart-vm";
		reg = <0x48001000 0x100>;
		clocks = <&gerda_pclk>;
		fifo-size = <8>;
	};
	serial@48002000 {
		compatible = "pioneer,gerda-sioext-vm";
		reg = <0x48002000 0x100>;
		clocks = <&gerda_pclk>;
		fifo-size = <64>;
		timeout = <1>;
		cts-gpio-number = <81>;
		auto-flow-control;
		force-auto-flow-control;
	};
};
DTS
"$dtc" -q -I dts -O dtb "$work/test.dts" -o "$work/test.dtb"
cat "$work/test.dts" "$here/gerda-boot-vm.dtsi" > "$work/machine.dts"
"$dtc" -q -b 1 -I dts -O dtb "$work/machine.dts" -o "$work/machine.dtb"
# A second VM gets the same valid flash contents but a changed partition
# length and undersized virtual resources. None may bind successfully.
sed -e 's/<0xb90000 0x1400000>/<0xb90000 0x1400001>/' \
    -e 's/<0x48003000 0xa0>/<0x48003000 0x9f>/' \
    -e 's/<0x48001000 0x100>/<0x48001000 0xff>/' \
    -e 's/<0x48002000 0x100>/<0x48002000 0xff>/' \
    -e 's/<0x03 0x2000000 0x10000>/<0x03 0x2000000 0xff>/' \
    "$work/test.dts" > "$work/reject.dts"
"$dtc" -q -I dts -O dtb "$work/reject.dts" -o "$work/reject.dtb"
# Keep the GPIO bank valid but truncate its separate select register.
# Also restore VExpress's 32-bit Ethernet bus width.
# Give this guest a blank, read-only aperture with no SquashFS magic.
sed -e 's/<0x48003108 4>/<0x48003108 2>/' \
    -e '/compatible = "pioneer,gerda-smsc911x-vm";/a\
                reg-io-width = <4>;
' "$work/test.dts" >"$work/override.dts"
"$dtc" -q -I dts -O dtb "$work/override.dts" -o "$work/override.dtb"
truncate -s 64M "$work/blank"
# Build a private read-only pflash disk. No access to a host block device.
truncate -s 64M "$work/flash"
dd if="$avh" bs=512 skip=$((0x225f400/512)) count=$((0x12ec000/512)) seek=$((0xb90000/512)) \
    status=none conv=notrunc of="$work/flash"
unsquashfs -no-progress -processors 1 -o $((0x225f400)) -d "$work/root" "$avh" \
    bin/busybox lib/ld-2.19-2014.04.so lib/libc-2.19-2014.04.so >/dev/null
cd "$work/root"
# An independent sample for unaligned reads across NOR page and sector
# boundaries, taken from the package before the guest mounts the flash.
dd if="$avh" iflag=skip_bytes skip=$((0x225f400)) bs=4096 count=3 status=none of=rootfs.sample
# A modular Ethernet stack needs the MDIO core and PHY library before
# smsc911x. A standalone build may have either dependency built in.
for dep in MDIO_BUS:mdio-bus PHYLIB:libphy; do
    opt=CONFIG_${dep%:*}
    if grep -qx "$opt=m" "$kernel/.config"; then
        cp "$kernel/drivers/net/phy/${dep#*:}.ko" lib/
    else
        grep -qx "$opt=y" "$kernel/.config" || { echo "Missing $opt"; exit 1; }
    fi
done
cp "$kernel/drivers/net/ethernet/smsc/smsc911x.ko" lib/
# This test module belongs only to the temporary board initramfs.
mkdir "$work/gpio-test"
cp "$here/gpio-irq-test.c" "$work/gpio-test/"
echo 'obj-m := gpio-irq-test.o' > "$work/gpio-test/Kbuild"
make -s -j"${JOBS:-$(nproc)}" -C "$kernel" ARCH=arm LLVM=1 KCFLAGS=-mno-unaligned-access \
    M="$work/gpio-test" W=1 modules
cp "$work/gpio-test/gpio-irq-test.ko" lib/
ln -s ld-2.19-2014.04.so lib/ld-linux-armhf.so.3
ln -s libc-2.19-2014.04.so lib/libc.so.6
ln -s busybox bin/sh
for app in board-test ethernet-guest; do
    clang --target=armv7-linux-gnueabihf -march=armv7-a -mno-unaligned-access -Os \
        -I"$kernel/usr/include" -fuse-ld=lld -Wall -Wextra -Werror -nostdlib -fno-stack-protector \
        -Wl,--dynamic-linker=/lib/ld-linux-armhf.so.3 -Wl,-z,noexecstack \
        "$here/$app.c" lib/libc.so.6 -o "bin/$app"
done
mkdir -p dev proc sys mnt
cat > init <<'INIT'
#!/bin/sh
set -eu
export PATH=/bin
busybox mount -t devtmpfs devtmpfs /dev
exec </dev/console >/dev/console 2>&1
trap 'echo AVH-GERDA-FAIL; busybox poweroff -f' EXIT
busybox mount -t proc proc /proc
busybox mount -t sysfs sysfs /sys
busybox grep -q arm,vexpress,v2p-ca9 /proc/device-tree/compatible
[ "$(busybox cat /sys/devices/system/cpu/online)" = 0-1 ]
[ "$(busybox cat /sys/devices/system/clocksource/clocksource0/current_clocksource)" = arm,sp804 ]
busybox grep -Eq '^[[:space:]]*[0-9]+:[[:space:]]+[1-9][0-9]*[[:space:]]+[1-9][0-9]*.* twd$' /proc/interrupts
busybox grep -q pioneer,gerda-uart-vm /proc/device-tree/serial@48001000/compatible
busybox grep -q pioneer,gerda-sioext-vm /proc/device-tree/serial@48002000/compatible
busybox grep -q pioneer,gerda-gpio-vm /proc/device-tree/gpio@48003000/compatible
busybox cat /proc/mtd
if busybox grep -q 'gerda_reject=' /proc/cmdline; then
    [ ! -e /sys/class/mtd/mtd0 ]
    [ ! -e /sys/bus/platform/devices/smsc911x.0 ]
    set -- 4e000000.ethernet 48003000.gpio
    if busybox grep -q 'gerda_reject=reject' /proc/cmdline; then
        set -- "$@" 48001000.serial 48002000.serial
    fi
    for device in "$@"; do
        [ -d "/sys/bus/platform/devices/$device" ]
        [ ! -e "/sys/bus/platform/devices/$device/driver" ]
    done
    echo AVH-GERDA-REJECT-PASS
    trap - EXIT
    busybox poweroff -f
    exit 0
fi
# A fresh probe must own the latch again and enable a new one-shot IRQ.
gpio_driver=/sys/bus/platform/drivers/gerdac-gpio
for cycle in 1 2; do
    before=$(busybox awk '/gerdac_backupoff$/ {print $2 + $3}' /proc/interrupts)
    [ -n "$before" ]
    busybox insmod /lib/gpio-irq-test.ko
    after=$(busybox awk '/gerdac_backupoff$/ {print $2 + $3}' /proc/interrupts)
    [ "$after" -eq "$((before + 1))" ]
    busybox rmmod gpio_irq_test
    if [ "$cycle" = 1 ]; then
        echo 48003000.gpio > "$gpio_driver/unbind"
        [ ! -e "$gpio_driver/48003000.gpio" ]
        if busybox grep -q gerdac_backupoff /proc/interrupts; then exit 1; fi
        echo 48003000.gpio > "$gpio_driver/bind"
    fi
done
echo AVH-GERDA-GPIO-IRQ-PASS
# The numbered files and exact commands of funcmng and libbt_stack. Line 144
# is the one funcmng drives. The power latch must stay out of reach.
gpio=/sys/class/gpio
[ "$(busybox cat $gpio/gpiochip0/base)" = 0 ]
[ "$(busybox cat $gpio/gpiochip0/ngpio)" = 195 ]
echo 144 > $gpio/export
echo out > $gpio/gpio144/direction
for value in 1 0 1; do
    echo $value > $gpio/gpio144/value
    [ "$(busybox cat $gpio/gpio144/value)" = $value ]
done
[ "$(busybox cat $gpio/gpio144/direction)" = out ]
echo 144 > $gpio/unexport
[ ! -e $gpio/gpio144 ]
if echo 150 > $gpio/export 2>/dev/null; then exit 1; fi
echo AVH-GERDA-GPIO-SYSFS-PASS
i=0
set -- 0 0xb90000 0x2010000 0x3af0000 0x3bf0000 0x3bf8000 0x3c00000
for name in kernel rootfs data log RWtest header image; do
    [ "$(busybox cat /sys/class/mtd/mtd$i/name)" = "$name" ]
    [ "$(busybox cat /sys/class/mtd/mtd$i/offset)" = "$(($1))" ]
    [ "$(busybox cat /sys/class/mtd/mtd$i/erasesize)" = 4096 ]
    [ "$(busybox cat /sys/class/block/mtdblock$i/ro)" = 1 ]
    shift
    i=$((i + 1))
done
[ ! -e /sys/class/mtd/mtd7 ]
[ "$(busybox cat /sys/class/tty/ttyS0/dev)" = 4:64 ]
[ "$(busybox cat /sys/class/tty/ttySM0/dev)" = 4:128 ]
busybox mount -o ro -t squashfs /dev/mtdblock1 /mnt
/mnt/bin/busybox cmp /bin/busybox /mnt/bin/busybox
[ -f /mnt/usr/lib/libisc.so ]
[ -e /sys/bus/platform/devices/smsc911x.0 ]
# Exercise a fresh PHY attach after the entire modular stack has gone away.
for attempt in 1 2; do
    [ ! -e /sys/class/net/eth0 ]
    for module in mdio-bus libphy smsc911x; do
        if [ -f "/lib/$module.ko" ]; then
            busybox insmod "/lib/$module.ko"
        fi
    done
    [ /sys/class/net/eth0/device -ef /sys/bus/platform/devices/smsc911x.0 ]
    [ "$(busybox cat /sys/class/net/eth0/address)" = 02:00:00:00:00:01 ]
    busybox ifconfig eth0 192.0.2.1 netmask 255.255.255.0 up
    [ /sys/class/net/eth0/phydev -ef /sys/bus/mdio_bus/devices/smsc911x-0:01 ]
    if [ "$attempt" = 1 ]; then
        /bin/board-test &
        serial_pid=$!
    fi
    busybox arping -b -c 3 -w 12 -I eth0 192.0.2.2
    [ "$(busybox cat /sys/class/net/eth0/carrier)" = 1 ]
    /bin/ethernet-guest
    [ "$(busybox cat /sys/class/net/eth0/statistics/rx_packets)" -ge 83 ]
    [ "$(busybox cat /sys/class/net/eth0/statistics/tx_packets)" -ge 83 ]
    for field in rx_errors tx_errors rx_dropped tx_dropped; do
        [ "$(busybox cat "/sys/class/net/eth0/statistics/$field")" = 0 ]
    done
    echo AVH-GERDA-SMSC911X-UDP-PASS
    if [ "$attempt" = 1 ]; then
        wait "$serial_pid"
    fi
    busybox ifconfig eth0 down
    for module in smsc911x libphy mdio-bus; do
        if [ -f "/lib/$module.ko" ]; then
            busybox rmmod "$module"
        fi
    done
    [ ! -e /sys/class/net/eth0 ]
    [ ! -e /sys/bus/mdio_bus/devices/smsc911x-0:01 ]
done
echo AVH-GERDA-ROM-PASS
echo AVH-GERDA-SMSC911X-PASS
trap - EXIT
busybox poweroff -f
INIT
chmod +x init
find . -print0 | cpio --null --quiet -H newc -o --owner=0:0 | gzip -n > ../root.gz
cd "$work"
base_vm=(-M vexpress-a9 -cpu cortex-a9 -smp 2 -m 256M -no-reboot
    -audio none -display none -kernel "$kernel/arch/arm/boot/zImage")
vm=("${base_vm[@]}" -monitor none -initrd root.gz)
boot='console=ttyAMA0 rdinit=/init LD_LIBRARY_PATH=/lib panic=1'
errors='AVH-GERDA-FAIL|Kernel panic|BUG:|Oops:|WARNING: CPU:|nobody cared|Disabling IRQ'
if [[ $ve_dtb == "$dtbs/avh-vexpress-v2p-ca9.dtb" ]]; then
    errors+='|smp_twd:|Calibrating local timer|Failed to create device link.*sysctl@1000'
fi
# No initramfs here. The kernel must find mtdblock1, mount SquashFS and
# execute the original BusyBox shell directly from the read-only aperture.
# A second console makes the boot observable on the emulated PL011.
args='console=ttyS0,115200n8 console=ttyAMA0,115200n8 root=/dev/mtdblock1 ro init=/bin/sh rootfstype=squashfs noinitrd rootwait panic=1'
checks='export PATH=/bin; busybox mount -t proc proc /proc &&
busybox mount -t sysfs sys /sys &&
busybox grep -q serial0:115200n8 /proc/device-tree/chosen/stdout-path &&
busybox grep -q /serial@48001000 /proc/device-tree/aliases/serial0 &&
[ /sys/devices/system/cpu/cpu0/of_node -ef /proc/device-tree/cpus/cpu@1 ] &&
busybox grep -qx 0 /sys/devices/system/cpu/online &&
busybox grep -qx arm,sp804 /sys/devices/system/clocksource/clocksource0/current_clocksource &&
busybox cat /proc/cpuinfo /proc/consoles /proc/mounts /proc/mtd /proc/interrupts /proc/iomem &&
echo AVH-GERDA-ROOT-PASS; busybox poweroff -f'
args+=" -- -c \"${checks//$'\n'/ }\""
(( ${#args} < 1024 ))
# ARM's __fixup_smp treats an A9 reporting one hardware CPU as UP, so the
# kernel would ignore MPIDR 1. Keep two hardware cores and boot only the
# one named in the stock DTS. First verify QEMU's two reset stubs, then
# swap their initial PCs. The loader devices supply no code or data.
machine_vm=("${base_vm[@]}" -nic none -dtb machine.dtb -append "$args"
    -drive if=pflash,format=raw,file=flash,readonly=on)
printf 'info roms\ninfo mtree\nquit\n' | timeout 15 qemu-system-arm "${machine_vm[@]}" -S \
    -monitor stdio -serial none | tr -d '\r' > machine-map
if ! grep -Eq '^addr=0*48000000 size=0x0*38 mem=ram name="smpboot"$' machine-map ||
    ! grep -Eq '^addr=0*60000000 size=0x0*1c mem=ram name="bootloader"$' machine-map ||
    ! grep -Eq '0*48000000-0*49ffffff .*ram\): vexpress\.sram$' machine-map; then
    echo "Unexpected VExpress reset or SRAM layout" >&2
    grep -E 'smpboot|bootloader|vexpress\.sram' machine-map >&2 || true
    exit 1
fi
timeout 60 qemu-system-arm "${machine_vm[@]}" -monitor none -serial file:machine \
    -device loader,cpu-num=0,addr=0x48000000 \
    -device loader,cpu-num=1,addr=0x60000000 </dev/null
tr -d '\r\000' <machine > "$out/machine.log"
if ! grep -Fxq AVH-GERDA-ROOT-PASS "$out/machine.log" ||
    ! grep -Fxq 'Booting Linux on physical CPU 0x1' "$out/machine.log" ||
    ! grep -Eq '^Hardware[[:space:]]*: Panasonic GERDA-C \(Device Tree\)$' "$out/machine.log" ||
    ! grep -Fxq '60000000-69bfffff : System RAM' "$out/machine.log" ||
    [[ $(grep -c ' : System RAM$' "$out/machine.log") != 1 ]] ||
    ! grep -Fxq 'VFS: Mounted root (squashfs filesystem) readonly on device 31:1.' "$out/machine.log" ||
    ! grep -Eq '^/dev/root / squashfs ro[, ]' "$out/machine.log" ||
    ! grep -Eq '^ttyS0[[:space:]]+.*\(E.*[[:space:]]4:64$' "$out/machine.log" ||
    ! grep -Eq '^[[:space:]]*[0-9]+:[[:space:]]+[1-9][0-9]* GIC-0 +29 Level +twd$' "$out/machine.log" ||
    grep -Eq "$errors|DT missing boot CPU|missing device node for CPU|aliased and non-aliased|smp_twd:|Calibrating local timer" "$out/machine.log"; then
    tail -n 72 "$out/machine.log"
    exit 1
fi
# Reuse only the DTB that actually booted Gerda on CPU1 with the stock NOR map.
install -m644 machine.dtb "$out/gerda-vm.dtb"
echo AVH-GERDA-ROOT-PASS
reject_vm() {
    local name=$1 disk=$2 reason=$3 log="$out/$1.log"
    timeout 60 qemu-system-arm "${vm[@]}" -nic none -serial "file:$name" -dtb "$name.dtb" \
        -drive "if=pflash,format=raw,file=$disk,readonly=on" \
        -append "$boot gerda_reject=$name" </dev/null
    tr -d '\r\000' <"$name" >"$log"
    if ! grep -Fxq AVH-GERDA-REJECT-PASS "$log" || ! grep -Fq "$reason" "$log" ||
        grep -Eq "$errors" "$log"; then
        tail -n 52 "$log"
        exit 1
    fi
}
reject_vm reject flash 'unexpected Gerda NOR layout'
reject_vm override blank 'no mapped Gerda rootfs'
grep -Fq 'unexpected SMSC override reg-io-width' "$out/override.log"
echo AVH-GERDA-REJECT-PASS
# Drive high inputs on 0, 31 and 194 in the VExpress SRAM fixture.
vm+=(-device loader,addr=0x48003040,data=0x80000001,data-len=4
     -device loader,addr=0x48003058,data=0x4,data-len=4)
rc=0
timeout 60 ./ethernet "${vm[@]}" -drive if=pflash,format=raw,file=flash,readonly=on \
    -serial file:console -dtb test.dtb -append "$boot" </dev/null || rc=$?
tr -d '\r\000' <console > "$out/rom.log"
if ((rc)) || ! grep -Fxq AVH-GERDA-ROM-PASS "$out/rom.log" ||
    ! grep -Fxq AVH-GERDA-MDIO-PASS "$out/rom.log" ||
    ! grep -Fxq AVH-GERDA-GPIO-BOOT-PASS "$out/rom.log" ||
    ! grep -Fxq AVH-GERDA-GPIO-IRQ-PASS "$out/rom.log" ||
    ! grep -Fxq AVH-GERDA-GPIO-VECTOR-PASS "$out/rom.log" ||
    ! grep -Fxq AVH-GERDA-GPIO-SMP-PASS "$out/rom.log" ||
    ! grep -Fxq AVH-GERDA-GPIO-CDEV-PASS "$out/rom.log" ||
    ! grep -Fxq AVH-GERDA-GPIO-SYSFS-PASS "$out/rom.log" ||
    ! grep -Fxq AVH-GERDA-UART-TTY-PASS "$out/rom.log" ||
    ! grep -Fxq AVH-GERDA-SIOEXT-TTY-PASS "$out/rom.log" ||
    ! grep -Fxq AVH-GERDA-SERIAL-IRQ-PASS "$out/rom.log" ||
    [[ $(grep -Fc 'Gerda FIFO ops on VExpress LAN9118' "$out/rom.log") != 2 ]] ||
    [[ $(grep -Fxc AVH-GERDA-SMSC911X-UDP-PASS "$out/rom.log") != 2 ]] ||
    ! grep -Fxq AVH-GERDA-SMSC911X-PASS "$out/rom.log" ||
    grep -Eq "$errors" "$out/rom.log"; then
    tail -n 40 "$out/rom.log"
    exit 1
fi
grep -E '^AVH-GERDA-.*-PASS$' "$out/rom.log"
