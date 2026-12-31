#!/bin/sh
# PID 1 on QEMU VExpress only. Preload this kernel's drivers, then start
# the same read-only userspace as the 3.14 transport and panel suite.
set -eu
export PATH=/bin
[ "$$" -eq 1 ]
busybox mount -t devtmpfs devtmpfs /dev
exec </dev/console >/dev/console 2>&1
trap 'echo AVH-LTS-WIRELESS-FAIL; busybox poweroff -f' EXIT
busybox mount -t proc proc /proc
busybox mount -t sysfs sysfs /sys
busybox grep -qw avh_lts_wireless=1 /proc/cmdline
busybox grep -q 'arm,vexpress,v2p-ca9' /proc/device-tree/compatible
[ "$(busybox uname -r)" = "6.18.71-avh-lab" ]
load() {
    for mod in "$@"; do
        busybox insmod "/lib/$mod.ko"
    done
}
# brcmfmac includes SDIO support even if the root device is NOR.
load mmc_core
if busybox grep -qw avh_gerda_vm=1 /proc/cmdline; then
    . /bin/check-guest.sh
    disk=/dev/mtdblock1
else
    [ "$(busybox cat /sys/devices/system/cpu/online)" = 0-1 ]
    load mmc_block armmmci
    disk=/dev/mmcblk0
fi
busybox insmod /lib/vfb.ko vfb_enable=1 mode_option=840x480-16 videomemorysize=2097152
load crc16 ecc ecdh_generic bluetooth hci_vhci rfcomm
load virtio_ring virtio virtio_mmio virtio-rng cfg80211 libarc4 mac80211
busybox insmod /lib/mac80211_hwsim.ko radios=3 regtest=5
load brcmutil brcmfmac brcmfmac-cyw brcmfmac-bca brcmfmac-wcc
load usbip-core vhci-hcd
[ -c /dev/fb0 ]
[ -c /dev/uinput ]
# The node can precede the end of SD discovery. Wait for a real sector
# read before mounting. A bad SquashFS image still fails immediately.
n=0
while [ ! -b "$disk" ] || ! busybox dd if="$disk" of=/dev/null bs=512 count=1 2>/dev/null; do
    n=$((n + 1))
    [ "$n" -le 5 ]
    busybox sleep 1
done
busybox mount -t squashfs -o ro "$disk" /root
if [ "$disk" = /dev/mtdblock1 ]; then
    busybox grep -q '^/dev/mtdblock1 /root squashfs ro,' /proc/mounts
    echo AVH-GERDA-WIRELESS-READY
fi
if busybox grep -qw avh_lts_projection=1 /proc/cmdline; then
    # Keep the LTS media components in private RAM. The stock SquashFS
    # and the reference 3.14 receiver stay byte-for-byte unchanged.
    busybox insmod /lib/iscdrv.ko vm=1
    load configfs libcomposite usb_f_fs dummy_hcd aoa-acs
    load snd-pcm
    busybox insmod /lib/gerda_pcm.ko vm=1
    if busybox grep -qw avh_gerda_vm=1 /proc/cmdline; then
        busybox grep -q '^6a400000-6a403fff : gerda-isc-control' /proc/iomem
        busybox grep -q '48004000-48004fff : gerda-isc-bells' /proc/iomem
        busybox grep -q '^6a000000-6a3fffff : gerda-pcm' /proc/iomem
    fi
    busybox mount -t tmpfs -o mode=0700,size=48m tmpfs /root/mnt
    dest=/root/mnt/livi
    busybox mkdir -m 700 "$dest"
    for app in avh-receiver avh-projection avh-projection-lab avh-phone-audio avh-phone-pcm avh-video-sink; do
        busybox cp "/bin/$app" "$dest/"
    done
    # The production helper uses the stock dynamic loader and CoreUtils.
    busybox cp /root/opt/avh-lab/avh-wired-mfi "$dest/"
    for item in stereo.raw main.h264 live.rgb565 alsa.conf; do
        busybox cp "/phone-audio/$item" "$dest/"
    done
fi
busybox umount /sys
busybox umount /proc
busybox mount -o move /dev /root/dev
echo AVH-LTS-WIRELESS-READY
exec busybox switch_root /root /opt/avh-lab/wireless virtual-test
