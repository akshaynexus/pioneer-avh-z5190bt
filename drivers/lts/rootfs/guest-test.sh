#!/bin/sh
# SPDX-License-Identifier: GPL-2.0-only
# PID 1 of the emulated board in test.sh.
set -eu
exec </dev/console >/dev/console 2>&1
trap 'echo "AVH-LTS-FAIL after: $step"; busybox dmesg | busybox tail -n 12; busybox poweroff -f' EXIT
step=mounts
mount -t sysfs sysfs /sys
busybox grep -q 'Gerda-C boot test on VExpress' /proc/device-tree/model
busybox grep -q '^/dev/root / squashfs ro' /proc/mounts

step=init
umount /proc
# Keep its output in the log, and stop where it would start 8.11's services.
busybox sed -e '/^exec [012]/d' -e 's|^exec /sbin/init.*|echo INIT-DONE|' /init > /tmp/init
/bin/sh /tmp/init > /tmp/init.log 2>&1
busybox cat /tmp/init.log
busybox grep -q '^INIT-DONE$' /tmp/init.log
# The device controller has no lab backend in the product module, and there
# is no EHCI node. Every other driver must have loaded.
[ "$(busybox grep -c '^init: .* is unavailable$' /tmp/init.log)" = 1 ]
busybox grep -q '^init: panasonic_udc is unavailable$' /tmp/init.log
for module in iscdrv vpu i2c_mn smsc911x gerda_pcm snd_pcm ehci_hcd usb_f_iap2 usb_f_ncm \
    libcomposite usb_storage sd_mod usbhid snd_usb_audio cdc_ncm fuse; do
    [ -d "/sys/module/$module" ] || { step="$step $module"; exit 1; }
done
for path in /dev/isc /dev/vpu /dev/i2c-3 /sys/class/sound/card0; do
    [ -e "$path" ] || { step="$step $path"; exit 1; }
done
step='init random'
[ -L /dev/random ]
echo AVH-LTS-INIT-PASS

step=modules
# funcmng's own commands, and the absolute path inside libaapsink.
rmmod ehci_hcd; insmod `find /lib/modules/ -name ehci-hcd.ko`; rmmod ehci_hcd
insmod /lib/modules/3.14.19/kernel/drivers/usb/host/ehci-hcd.ko
insmod /lib/modules/3.14.19/extra/aic_load_fw.ko; insmod /lib/modules/3.14.19/extra/cfg80211.ko
insmod /lib/modules/3.14.19/extra/aic8800_fdrv.ko
[ -d /sys/module/aic8800_fdrv ]
echo AVH-LTS-MODULES-PASS

step=data
# The emulated flash is read-only and blank here, so the unchanged script
# must fall back to memory instead of failing.
/bin/sh /usr/bin/data_mounter.sh >/tmp/data.log 2>&1 || :
busybox grep -q '^tmpfs /data tmpfs' /proc/mounts || { busybox cat /tmp/data.log; exit 1; }
[ -d /data/root ] && [ -d /data/bluetooth ]
busybox umount /data
echo AVH-LTS-DATA-READONLY-PASS
# The same script with a writable stand-in of the partition's size. ext4 has
# to load itself through mount. Run it blank, then again with saved data.
step=ext4
[ ! -d /sys/module/ext4 ]
busybox dd if=/dev/zero of=/tmp/disk bs=1 count=0 seek=28180480 2>/dev/null
busybox losetup /dev/loop0 /tmp/disk
busybox sed 's/mtdblock2/loop0/g' /usr/bin/data_mounter.sh > /tmp/data.sh
/bin/sh /tmp/data.sh >/tmp/data.log 2>&1 || :
busybox grep -q '^/dev/loop0 /data ext4 rw' /proc/mounts || { busybox cat /tmp/data.log; exit 1; }
echo paired > /data/bluetooth/record
# BusyBox also detaches the loop device here.
busybox umount /data
busybox losetup /dev/loop0 /tmp/disk
/bin/sh /tmp/data.sh >/tmp/data.log 2>&1 || :
busybox grep -q '^SUCCESS: mount Data partition' /tmp/data.log || { busybox cat /tmp/data.log; exit 1; }
[ "$(busybox cat /data/bluetooth/record)" = paired ]
busybox umount /data
echo AVH-LTS-DATA-EXT4-PASS

step=hub
busybox insmod /tmp/dummy_hcd.ko is_super_speed=0
set -- /sys/bus/usb/devices/usb*
[ $# = 1 ]
hub=$1
wait_for() {
    n=0
    while [ "$n" -lt 50 ]; do
        if [ "$1" = on ]; then
            [ ! -e "$hub/$2" ] || return 0
        else
            [ -e "$hub/$2" ] || return 0
        fi
        busybox usleep 100000
        n=$((n + 1))
    done
    return 1
}
port="${hub##*/usb}-1"
insmod `find /lib/modules/ -name g_zero.ko`
wait_for on "$port"
step='hub status'
busybox cat "$hub/port_status"
set -- $(busybox cat "$hub/port_status")
# Hub line, then port 1 with power, enable and connect set.
[ $# = 4 ] && [ "$1 $2 $3" = "0 00000000 1" ]
[ "$((0x$4 & 0x103))" = "$((0x103))" ]
[ -z "$(busybox cat "$hub/oc_ind")" ]
[ ! -e "$hub/$port/port_ctrl" ] && [ ! -e "$hub/$port/port_status" ]
step='hub power'
# funcmng writes exactly these values to switch the vehicle port.
echo "0 8 0x0001" > "$hub/port_ctrl"
wait_for off "$port"
set -- $(busybox cat "$hub/port_status")
[ "$((0x$4 & 0x101))" = 0 ]
# Upstream's hub worker would have restored the power by now.
busybox sleep 3
set -- $(busybox cat "$hub/port_status")
[ "$((0x$4 & 0x101))" = 0 ] && [ ! -e "$hub/$port" ]
echo "1 8 0x0001" > "$hub/port_ctrl"
wait_for on "$port"
step='hub input'
for bad in '' 1 '1 8' '1 8 0' '1 8 2' '1 8 0x401ff' '1 ffff 1' x; do
    if echo "$bad" > "$hub/port_ctrl" 2>/dev/null; then step="$step: $bad"; exit 1; fi
done
wait_for on "$port"
rmmod g_zero
wait_for off "$port"
busybox rmmod dummy_hcd
[ ! -e "$hub" ]
echo AVH-LTS-HUB-PASS
echo AVH-LTS-ROOTFS-PASS
trap - EXIT
busybox poweroff -f
