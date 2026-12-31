#!/usr/bin/env bash
# The Linux 3.14 driver uses unmodified upstream Kbuild and C sources.
# Run separately from the fast Rust workflow. No installing or module loading.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$here/sources"
cd "$here/sources"
. "$here/parallel.sh"
bash ../fetch-archive.sh https://cdn.kernel.org/pub/linux/kernel/v3.x/linux-3.14.19.tar.xz
bash ../fetch-archive.sh https://www.mpfr.org/mpfr-3.1.6/mpfr-3.1.6.tar.xz
bash ../fetch-archive.sh https://mirrors.edge.kernel.org/pub/tools/crosstool/files/bin/x86_64/4.9.4/x86_64-gcc-4.9.4-nolibc-arm-linux-gnueabi.tar.xz
sha256sum --check ../SHA256SUMS
# Linux 3.14 makefiles require a path without spaces.
base=${TMPDIR:-/tmp}
[[ $base == /* && $base != *[[:space:]]* ]] || { echo "Kbuild needs a space-free absolute TMPDIR" >&2; exit 1; }
work=$(mktemp -d "$base/avh-kbuild-XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
for archive in linux-3.14.19.tar.xz mpfr-3.1.6.tar.xz x86_64-gcc-4.9.4-nolibc-arm-linux-gnueabi.tar.xz; do
    tar -xf "$archive" -C "$work"
done
cd "$work/mpfr-3.1.6"
./configure --quiet --prefix="$work/local" --disable-static CFLAGS="-O2 -std=gnu11"
avh_make -s -C src
avh_make -s -C src install
export LD_LIBRARY_PATH="$work/local/lib"
export CROSS_COMPILE="$work/gcc-4.9.4-nolibc/arm-linux-gnueabi/bin/arm-linux-gnueabi-"
export ARCH=arm KBUILD_BUILD_USER=avh KBUILD_BUILD_HOST=offline KBUILD_BUILD_TIMESTAMP="2018-11-15 00:00:00 +0000" KBUILD_BUILD_VERSION=1
cd "$work/linux-3.14.19"
# Do not embed the random temporary directory in __FILE__ for ARM headers.
kernel_make(){ avh_make -s srctree=. HOSTCFLAGS="-O2 -fcommon -std=gnu89 -Wno-error" "$@"; }
kernel_make multi_v7_defconfig
scripts/config -e MODULES -e MODULE_UNLOAD -e MMC -e CFG80211 -e WLAN \
    -m BRCMFMAC -e BRCMFMAC_SDIO -d BRCMFMAC_USB -d BRCMDBG \
    -e UNUSED_SYMBOLS -e JUMP_LABEL -e DYNAMIC_DEBUG -e DEBUG_FS
# Virtual test devices on the isolated VExpress machine.
scripts/config -e MAC80211 -e MAC80211_HWSIM -e CRYPTO_CCM -e CRYPTO_CMAC \
    -e IPV6 -e IP_MULTICAST -e TMPFS -e PACKET -e RFKILL -e NAMESPACES -e NET_NS -e DEVPTS_MULTIPLE_INSTANCES \
    -e CMDLINE_FROM_BOOTLOADER -d LOCALVERSION_AUTO -d USB_DUMMY_HCD -e USB_GADGET \
    -d ARCH_OMAP2PLUS_TYPICAL -d CPU_IDLE -d PM_RUNTIME -d SUSPEND -d HIBERNATION -e STAGING -m USBIP_CORE -m USBIP_VHCI_HCD -d USBIP_HOST \
    -e BT -e BT_RFCOMM -e BT_HCIVHCI -e BT_BNEP -e BT_HCIUART -e BT_HCIUART_H4 \
    -e FB -e FB_ARMCLCD -e FB_VIRTUAL -e INPUT_EVDEV -e INPUT_MISC -e INPUT_UINPUT \
    -e VIRTIO_MMIO -e VIRTIO_CONSOLE
kernel_make olddefconfig
grep -qx 'CONFIG_VIRTIO_CONSOLE=y' .config
grep -qx 'CONFIG_VIRTIO_MMIO=y' .config
kernel_make zImage vexpress-v2p-ca9.dtb
mkdir -p "$here/../out/vm"
cp arch/arm/boot/{zImage,dts/vexpress-v2p-ca9.dtb} "$here/../out/vm/"
base=drivers/net/wireless/brcm80211
kernel_make M="$base" modules
kernel_make M=drivers/staging/usbip modules
mkdir -p "$here/reference"
cp drivers/staging/usbip/{usbip-core.ko,vhci-hcd.ko} "$here/reference/"
cp drivers/staging/usbip/Module.symvers "$here/reference/usbip.symvers"
LC_ALL=C sort -o "$here/reference/usbip.symvers" "$here/reference/usbip.symvers"
cp .config "$here/reference/multi_v7.config"
cp "$base"/{brcmfmac/brcmfmac.ko,brcmutil/brcmutil.ko,Module.symvers} "$here/reference/"
LC_ALL=C sort -o "$here/reference/Module.symvers" "$here/reference/Module.symvers"
printf '%s\n' "Built upstream SDIO modules under drivers/reference. Hardware and kernel ABI remain unverified."
