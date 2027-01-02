#!/usr/bin/env bash
# Private initramfs, no disk, network or USB passthrough. Stock BusyBox runs
# the current watcher against fixture IDs. Module insertion and /sys/module are real.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# The 3.14 guest must share the receiver's structure layout, see unit_abi.c.
vm=$(cd "${3:-${AVH_UNIT_VM:?unit-layout guest kernel directory}}" && pwd)
stock=$1 overlay=$2
work=$(mktemp -d "${TMPDIR:-/tmp}/avh-aic-vm-XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
mkdir -p "$work/root/"{bin,dev,proc,sys,tmp,fixture/usb/1-1,fixture/nodes/001}
cd "$work/root"
if [[ $# == 3 ]]; then
    release=6.18.71-avh-lab
    mkdir -p lib/firmware usr/sbin
    cp "$overlay"/lib/{cfg80211,aic_load_fw,aic8800_fdrv}.ko lib/
    cp -r "$overlay"/lib/firmware/{aic8800D80,regulatory.db,regulatory.db.p7s} lib/firmware/
    cp "$overlay/usr/sbin/avh-wifi-setup.sh" usr/sbin/
    grep -qx 'modules=/lib' usr/sbin/avh-wifi-setup.sh
else
    release=3.14.19
    cp -r "$overlay"/* .
    install -m755 "$here/avh-wifi-setup.sh" usr/sbin/
fi
cp "$stock/bin/busybox" bin/
for cmd in sh mkdir rmdir insmod sleep printf rm grep cat mv pidof sync; do ln -s busybox "bin/$cmd"; done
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
if [ -e /lib/cfg80211.ko ]; then [ ! -d /sys/module/cfg80211 ]; fi
echo 8d81 > idProduct
sleep 3
[ -d /sys/module/aic8800_fdrv ]
[ -d /sys/module/cfg80211 ]
rm idVendor
sleep 3
grep -q '"state":"NoWifiDetected"' /run/avh-wireless.status
echo a69c > idVendor
sleep 3
grep -q '"state":"RadioDetected"' /run/avh-wireless.status
[ "$(grep -c 'Inserting aic_load_fw' /run/avh-wifi.log)" = 1 ]
[ "$(grep -c 'Inserting aic8800_fdrv' /run/avh-wifi.log)" = 1 ]
: > /tmp/avh-bypass
sleep 3
cat /run/avh-wifi.log
[ ! -d /run/avh-wifi.lock ]
[ "$(grep -c 'Watching' /run/avh-wifi.log)" = 1 ]
extra=/lib/modules/3.14.19/extra
if [ -e "$extra/vhci-hcd.ko" ]; then
    insmod "$extra/usbip-core.ko"
    insmod "$extra/vhci-hcd.ko"
    # Registering the host allocates a root hub through the USB core.
    hub=
    for dev in /sys/bus/usb/devices/usb*; do
        case "$(cat "$dev/serial" 2>/dev/null)" in vhci_hcd*) hub=$dev ;; esac
    done
    [ -n "$hub" ]
    [ "$(cat "$hub/idVendor")" = 1d6b ]
    echo VHCI-HUB-PASS
fi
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
grep -Fxq "$release" ../console
awk -v release="$release" '$0==release {found=1} found' ../console
grep -Fxq AIC-INSERT-PASS ../console
[[ ! -e $overlay/lib/modules/3.14.19/extra/vhci-hcd.ko ]] || grep -Fxq VHCI-HUB-PASS ../console
if grep -Eq 'Oops:|Kernel panic|BUG:|Unknown symbol|Failed to insert|failed to load regulatory.db' ../console; then exit 1; fi
