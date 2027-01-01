#!/usr/bin/env bash
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
work=$1 avh=$2
kernel=$work/linux-6.18.71
out=$work/artifacts
root=$work/guest
stock=$work/stock
export PATH="$repo/tools/bin:$PATH"
[[ $(cat "$kernel/include/config/kernel.release") == 6.18.71-avh-lab ]]
echo "f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269  $avh" | sha256sum --quiet -c -
unsquashfs -no-progress -processors 2 -o $((0x225f400)) -d "$stock" "$avh" \
    bin/busybox usr/bin/funcmng lib/{ld,libc,librt,libm,libpthread,libdl}-2.19-2014.04.so \
    usr/lib/{libisc.so,libasound.so.2.0.0,libvpu.so.0.0.0,libomxil-bellagio.so.0.0.0} \
    .omxregister lib/libgcc_s.so.1 \
    usr/lib/{libomxvpu.so.0.0.0,libScreenStream.so,libcom.so,libglib-2.0.so.0.4200.0,gstreamer-0.10/libgstomx.so} \
    usr/lib/gstreamer-0.10/libgst{app,coreelements,coreindexers,videoparsersbad}.so \
    usr/lib/lib{gmodule,gobject,gthread}-2.0.so.0.4200.0 usr/lib/libffi.so.6.0.2 \
    usr/lib/libgst{app,pbutils,video}-0.10.so.0.25.0 usr/lib/lib{gstbase,gstreamer}-0.10.so.0.30.0 \
    usr/lib/libgstcodecparsers-0.10.so.23.0.0 \
    lib/modules/3.14.19 >/dev/null
cp "$stock/bin/busybox" "$root/bin/"
ln -s busybox "$root/bin/sh"
cp "$stock/lib/libc-2.19-2014.04.so" "$root/lib/libc.so.6"
cp "$stock/lib/ld-2.19-2014.04.so" "$root/lib/ld-linux-armhf.so.3"
cp "$stock/usr/lib/libisc.so" "$root/lib/"
cp "$work"/wireless-regdb-2026.09.03/regulatory.db{,.p7s} "$root/lib/firmware/"
cp "$here/guest-init" "$root/init"
cp "$here/board/check-guest.sh" "$root/bin/check-guest.sh"
cp "$kernel/arch/arm/boot/zImage" "$out/"
cp "$kernel/arch/arm/boot/dts/arm/avh-vexpress-v2p-ca9.dtb" "$out/vexpress-v2p-ca9.dtb"
# Keep the packed kernel for size checks and cold boots. The interactive
# emulator can load the identical uncompressed code directly into its RAM.
rustc -O --edition=2021 "$here/vexpress_image.rs" -o "$work/wrap-image"
"$work/wrap-image" "$kernel/arch/arm/boot/Image" "$out/vexpress.uImage"
cmp "$kernel/arch/arm/boot/Image" <(tail -c +65 "$out/vexpress.uImage")
# Account for the package's zImage field independently from the much larger
# raw NOR partition. This is a size check only. No AVH bytes are written.
limit=$((0x225ea00 - 0x1f02c00))
bytes=$(stat -c '%s' "$out/zImage")
printf 'zImage_bytes=%d\nstock_slot_bytes=%d\nremaining_bytes=%d\n' \
    "$bytes" "$limit" "$((limit - bytes))" | tee "$out/size.txt"
((bytes <= limit)) || { echo 'Compressed kernel exceeds the original size budget' >&2; exit 1; }
cp "$kernel/.config" "$out/kernel.config"
cp "$kernel/Module.symvers" "$out/"
while read -r object; do
    module=${object%.o}.ko
    [[ -f $kernel/$module && ! -e $root/lib/${module##*/} ]]
    install -m644 "$kernel/$module" "$root/lib/"
done < "$kernel/modules.order"
# Only PCM and VPU link to ISC. The VPU test installs the shared libraries
# used by the audio clients, so keep these producers in dependency order.
media() {
    local component
    "$here/isc/build.sh" "$root" "$kernel" "$work/isc" "$stock"
    for component in pcm vpu; do
        mkdir "$work/$component"
        cp "$here/board/gerda-memory.h" "$here/$component/"{Makefile,*.c} "$work/$component/"
        make -s -j"${JOBS:-$(nproc)}" -C "$kernel" ARCH=arm LLVM=1 KCFLAGS=-mno-unaligned-access M="$work/$component" \
            KBUILD_EXTRA_SYMBOLS="$work/isc/Module.symvers" modules
        install -m644 "$work/$component/"*.ko "$root/lib/"
        "$here/$component/build-test.sh" "$root" "$stock"
    done
    "$here/pcm/build-music.sh" "$root" "$stock" "$work/music"
    "$here/projection/audio/build.sh" "$root" "$stock"
}
# The video fixture and the audio clients write distinct files in this
# directory. Create it before either starts. Only projection uses Cargo.
mkdir -p "$root/phone-audio"
. "$here/jobs.sh"
avh_logs=$work/stage-logs
mkdir "$avh_logs"
trap 'avh_stop; exit 130' INT TERM HUP
avh_start projection "$here/projection/build.sh" "$root" "$work" "$kernel"
avh_start media media
avh_start radio "$here/radio.sh" "$kernel" "$work" "$root"
avh_start usb "$here/usb/build.sh" "$root" "$kernel" "$stock"
avh_start i2c "$here/i2c/build.sh" "$root" "$kernel" "$stock" "$avh"
avh_start aoa "$here/aoa/build.sh" "$root" "$kernel" "$work/aoa" "$avh"
avh_join
# Each strip operates on a different .ko. Generate the manifest only after
# every worker has succeeded, retaining the original C-locale glob order.
modules=("$root"/lib/*.ko)
printf '%s\0' "${modules[@]}" | xargs -0 -n1 -P "${JOBS:-$(nproc)}" bash -eu -o pipefail -c '
    llvm-strip --strip-debug "$1"
    llvm-readelf -h "$1" | grep -E "Machine: +ARM$" >/dev/null
    strings "$1" | grep "^vermagic=6[.]18[.]71-avh-lab " >/dev/null
    case ${1##*/} in
        iscdrv.ko|gerda_pcm.ko|vpu.ko|i2c-mn.ko|panasonic_udc.ko|g_carplay.ko|g_iap2.ko|usb_f_iap2.ko|aoa-acs.ko|g_avh_lab.ko)
            llvm-readelf -A "$1" | grep -A1 CPU_unaligned_access | grep -F "Not Permitted" >/dev/null ||
                { echo "Missing strict ARM alignment in $1" >&2; exit 1; } ;;
    esac
' verify-module
printf '%s\n' "${modules[@]##*/}" > "$out/modules.txt"
"$here/inventory.sh" "$stock" "$root" "$out" "$kernel" > "$out/driver-coverage.tsv"
(
    cd "$root"
    # Stable ordering, timestamps, numeric ownership and inode numbers.
    find . -exec touch -h -d @1798019100 {} +
    # Keep both panel storage transports available. Each boot loads only
    # its own drivers. Keep test programs and vendor libraries separate.
    printf '%s\0' sys lib lib/{mmc_core,mmc_block,armmmci,vfb,virtio_ring,virtio,virtio_mmio,virtio_console,virtio-rng,virtio_blk}.ko |
        LC_ALL=C sort -z | cpio --reproducible --null --quiet -o -H newc --owner 0:0 |
        gzip -n -1 > "$out/panel.cpio.gz"
    find . -print0 | LC_ALL=C sort -z | cpio --reproducible --null --quiet -o \
        -H newc --owner 0:0 | gzip -n > "$out/lab.cpio.gz"
)
