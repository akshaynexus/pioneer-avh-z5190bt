#!/usr/bin/env bash
# Build only the overlay. Never install on the host or rewrite the AVH.
set -euo pipefail
export LC_ALL=C
umask 022
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
drivers="$repo/drivers"
src="$drivers/sources"
revision=0653fa1324d42681bc3cfdc5aaf649c01f229f53
source "$drivers/parallel.sh"
# Kbuild cannot build under a path with spaces, so never use the checkout.
tmp=${TMPDIR:-/tmp}
[[ $tmp != *[[:space:]]* ]] || { echo 'TMPDIR must not contain spaces.' >&2; exit 1; }
work=$(mktemp -d "$tmp/avh-aic-build-XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
stock=$work/stock
output=$work/out
root=$output/rootfs
modules=$root/lib/modules/3.14.19/extra
firmware=$root/lib/firmware/aic8800D80
mkdir -p "$modules" "$firmware" "$root/usr/sbin"

(cd "$src" && sha256sum --check ../SHA256SUMS)
cd "$work"
# Extract the actual reference module, userspace loader and libc from Part 1.
unsquashfs -no-progress -o $((0x225f400)) -d "$stock" "$repo/firmware/CVJ2791-G.avh" \
    lib/modules/3.14.19/extra/vpu.ko lib/ld-2.19-2014.04.so lib/ld-linux-armhf.so.3 \
    lib/libc-2.19-2014.04.so lib/libc.so.6 bin/busybox
git init -q upstream
git -C upstream fetch -q --depth=1 "${AIC_SOURCE:-https://github.com/shenmintao/aic8800d80.git}" "$revision"
git -C upstream checkout -q --detach "$revision"
git -C upstream apply "$here/linux-3.14-usb.patch"
driver=$work/upstream/drivers/aic8800
# Match module metadata to normal-mode files actually staged for this USB ID.
sed 's|.*|MODULE_FIRMWARE("aic8800D80/&");|' "$here/firmware.list" > "$driver/aicwf_firmware.h"
while read -r file; do
    install -m644 "upstream/fw/aic8800D80/$file" "$firmware/"
done < "$here/firmware.list"

for archive in linux-3.14.19.tar.xz mpfr-3.1.6.tar.xz x86_64-gcc-4.9.4-nolibc-arm-linux-gnueabi.tar.xz; do
    tar -xf "$src/$archive"
done
cd mpfr-3.1.6
./configure --quiet --prefix="$work/local" --disable-static CFLAGS="-O2 -std=gnu11"
avh_make -s -C src > "$work/mpfr.log"
avh_make -s -C src install > "$work/install.log"
export LD_LIBRARY_PATH="$work/local/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export CROSS_COMPILE="$work/gcc-4.9.4-nolibc/arm-linux-gnueabi/bin/arm-linux-gnueabi-"
export ARCH=arm KBUILD_BUILD_USER=avh KBUILD_BUILD_HOST=offline KBUILD_BUILD_VERSION=1
export KBUILD_BUILD_TIMESTAMP="2018-11-15 00:00:00 +0000"
cd "$work/linux-3.14.19"
kernel_make() {
    avh_make -s srctree=. HOSTCFLAGS="-O2 -fcommon -std=gnu89 -Wno-error" \
        CROSS_COMPILE="$CROSS_COMPILE" "$@"
}
# Recovered by comparing stock kernel code with this tree. The layout check
# below fails the build if the config, the patch or the headers drift.
patch -p1 --fuzz=0 < "$here/unit-abi.patch"
cp "$here/unit-abi.config" .config
kernel_make olddefconfig
cmp .config "$here/unit-abi.config"
kernel_make modules_prepare
mkdir unit-abi
cp "$here/unit_abi.c" unit-abi/
echo 'obj-m := unit_abi.o' > unit-abi/Makefile
kernel_make M=unit-abi modules
echo 'Receiver kernel layout matches'
# Guest kernel with the same layout, for the insertion test. Cached by input.
unit_vm="$repo/out/vm-unit"
unit_key=$(cat "$here/unit-abi.config" "$here/unit-abi.patch" "$drivers/SHA256SUMS" | sha256sum)
if [[ ! -f $unit_vm/zImage || $(cat "$unit_vm/key" 2>/dev/null) != "$unit_key" ]]; then
    kernel_make zImage vexpress-v2p-ca9.dtb
    mkdir -p "$unit_vm"
    rm -f "$unit_vm/key"
    cp arch/arm/boot/{zImage,dts/vexpress-v2p-ca9.dtb} "$unit_vm/"
    echo "$unit_key" > "$unit_vm/key"
fi
kernel_make headers_install
# Relative M keeps random temporary paths out of __FILE__ strings. The upstream
# Ubuntu selector enables /lib/firmware/aic8800D80 in the firmware_class path.
ln -s "$driver" aic8800
kernel_make M=aic8800 KDIR="$PWD" CONFIG_PLATFORM_UBUNTU=y CONFIG_USE_5G=y \
    CONFIG_DEBUG_FS=n CONFIG_AIC_ZLP_QUIRK=n CONFIG_USE_WIRELESS_EXT=n \
    CONFIG_USE_FW_REQUEST=y CONFIG_PREALLOC_RX_SKB=n CONFIG_PREALLOC_TXQ=n \
    CONFIG_TXRX_THREAD_PRIO=n CONFIG_FILTER_TCP_ACK=n CONFIG_USB_ALIGN_DATA=n \
    KCFLAGS=-mno-unaligned-access modules
for name in aic_load_fw aic8800_fdrv; do
    "${CROSS_COMPILE}strip" --strip-debug -o "$modules/$name.ko" "$driver/$name/$name.ko"
    chmod 644 "$modules/$name.ko"
done
# These four lines are printed for every USB read. The receiver starts Linux
# with "debug" on a 115200 baud console, where they take longer than the read.
patch -p1 --fuzz=0 < "$here/usbip-quiet.patch"
kernel_make M=drivers/staging/usbip modules
for name in usbip-core vhci-hcd; do
    "${CROSS_COMPILE}strip" --strip-debug -o "$modules/$name.ko" "drivers/staging/usbip/$name.ko"
    chmod 644 "$modules/$name.ko"
done

armcc() {
    "${CROSS_COMPILE}gcc" -std=gnu99 -march=armv7-a -mthumb -mfloat-abi=hard \
        -mfpu=vfpv3-d16 -mno-unaligned-access -Os -Wall -Wextra -Werror -nostdlib \
        -isystem "$PWD/usr/include" -Wl,-z,max-page-size=4096 -Wl,-z,noexecstack \
        -Wl,--build-id=none "$@" "$stock/lib/libc.so.6" -Wl,-rpath-link,"$stock/lib"
}
helper=$root/usr/sbin/aic-modeswitch
armcc -s -Wl,--dynamic-linker=/lib/ld-linux-armhf.so.3 "$here/aic-modeswitch.c" -o "$helper"
armcc -fPIC -shared "$here/mock-usb.c" -o "$work/mock.so"
install -m755 "$here/avh-wifi-setup.sh" "$root/usr/sbin/"
cd "$output"
{
    echo "shenmintao/aic8800d80 $revision"
    python3 "$here/verify.py" "$stock/lib/modules/3.14.19/extra/vpu.ko" "$modules" symbols.csv
    python3 "$here/test-runtime.py" "$stock" "$root" "$work/mock.so"
    if command -v qemu-system-arm >/dev/null; then
        AVH_UNIT_VM="$unit_vm" "$here/vexpress.sh" "$stock" "$root"
    else
        echo 'VExpress skipped (missing qemu-system-arm)'
    fi
    tar --sort=name --owner=0 --group=0 --numeric-owner --mtime=@0 -C rootfs -cf - . | xz -T1 -6 > aic8800.tar.xz
    xz -t aic8800.tar.xz
    mkdir "$work/check"
    tar -C "$work/check" -xJf aic8800.tar.xz
    diff -r rootfs "$work/check"
    python3 "$here/sizes.py"
    if command -v mksquashfs >/dev/null; then
        mksquashfs rootfs "$work/overlay.squashfs" -comp xz -b 131072 -all-root \
            -no-progress -noappend -nopad -all-time 0 -mkfs-time 0 > "$work/squash.log"
        echo "$(stat -c %s "$work/overlay.squashfs") bytes standalone XZ SquashFS (128 KiB blocks, unpadded)"
    fi
} | tee verification.txt
find rootfs -type f | sort | xargs sha256sum > SHA256SUMS
sha256sum aic8800.tar.xz >> SHA256SUMS
sha256sum --quiet -c SHA256SUMS
if [[ -d "$here/out" ]]; then mv "$here/out" "$work/previous"; fi
mv "$output" "$here/out"
echo "Verified overlay in $here/out"
