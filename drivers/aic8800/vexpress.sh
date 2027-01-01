#!/usr/bin/env bash
# Private initramfs, no disk, network or USB passthrough. Stock BusyBox runs
# the current watcher against fixture IDs. Module insertion and /sys/module are real.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
vm=$(cd "$here/../../out/vm" && pwd)
stock=$1 overlay=$2
work=$(mktemp -d "${TMPDIR:-/tmp}/avh-aic-vm-XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
mkdir -p "$work/root/"{bin,dev,proc,sys,tmp,fixture/usb/1-1,fixture/nodes/001}
cd "$work/root"
cp -r "$overlay"/* .
install -m755 "$here/avh-wifi-setup.sh" usr/sbin/
cp "$stock/bin/busybox" bin/
for cmd in sh mkdir rmdir insmod sleep printf rm grep cat mv pidof; do ln -s busybox "bin/$cmd"; done
ln -s tmp run
ln -s /dev/null fixture/nodes/001/002
cp -L "$stock"/lib/{ld-linux-armhf.so.3,libc.so.6} lib/
sed -i -e 's|/sys/bus/usb/devices|/fixture/usb|g' -e 's|/dev/bus/usb|/fixture/nodes|g' usr/sbin/avh-wifi-setup.sh
cat > usr/sbin/aic-modeswitch <<'STUB'
#!/bin/sh
echo "$1" >> /tmp/calls
STUB
cat > init <<'INIT'
#!/bin/sh
set -e
export PATH=/bin:/usr/sbin
/bin/busybox mount -t devtmpfs devtmpfs /dev
exec </dev/console >/dev/console 2>&1
/bin/busybox mount -t proc proc /proc
/bin/busybox mount -t sysfs sysfs /sys
/bin/busybox uname -r
cd /fixture/usb/1-1
echo 1 > busnum
echo 2 > devnum
echo 1111 > idVendor
echo 1111 > idProduct
echo AIC > manufacturer
echo disk > product
: > /tmp/avh-bypass
avh-wifi-setup.sh
[ ! -e /run/avh-wifi.log ]
rm /tmp/avh-bypass
avh-wifi-setup.sh
avh-wifi-setup.sh
sleep 1
[ -d /run/avh-wifi.lock ]
[ ! -e /tmp/calls ]
grep -q '"state":"NoWifiDetected"' /run/avh-wireless.status
echo 88M80 > product
sleep 4
[ "$(cat /tmp/calls)" = /fixture/nodes/001/002 ]
grep -q '"state":"RadioDetected"' /run/avh-wireless.status
[ ! -d /sys/module/aic_load_fw ]
echo a69c > idVendor
echo 8d80 > idProduct
sleep 3
[ -d /sys/module/aic_load_fw ]
[ ! -d /sys/module/aic8800_fdrv ]
echo 8d81 > idProduct
sleep 3
[ -d /sys/module/aic8800_fdrv ]
rm idVendor
sleep 3
grep -q '"state":"NoWifiDetected"' /run/avh-wireless.status
: > /tmp/avh-bypass
sleep 3
cat /run/avh-wifi.log
[ ! -d /run/avh-wifi.lock ]
[ "$(grep -c 'Watching' /run/avh-wifi.log)" = 1 ]
cat /proc/modules
echo AIC-INSERT-PASS
/bin/busybox poweroff -f
INIT
chmod 755 init usr/sbin/aic-modeswitch
find . -print0 | cpio --null --quiet -o -H newc --owner 0:0 | gzip -n > ../init.gz
timeout 45 qemu-system-arm -M vexpress-a9 -smp 2 -m 512M -display none -serial stdio \
    -monitor none -nic none -no-reboot -audio none \
    -kernel "$vm/zImage" -dtb "$vm/vexpress-v2p-ca9.dtb" -initrd ../init.gz \
    -append 'console=ttyAMA0 rdinit=/init LD_LIBRARY_PATH=/lib panic=1' > ../serial 2>&1 || {
        tail -40 ../serial
        exit 1
    }
tr -d '\000\r' < ../serial > ../console
sed -n '/^3\.14\.19$/,$p' ../console
grep -q '^AIC-INSERT-PASS' ../console
! grep -Eq 'Oops:|Kernel panic|BUG:|Unknown symbol' ../console
