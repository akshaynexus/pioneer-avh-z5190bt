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
    bin/busybox lib/{ld,libc,librt,libm,libpthread,libdl}-2.19-2014.04.so \
    usr/lib/{libisc.so,libvpu.so.0.0.0,libomxil-bellagio.so.0.0.0} lib/modules/3.14.19 >/dev/null
cp "$stock/bin/busybox" "$root/bin/"
ln -s busybox "$root/bin/sh"
cp "$stock/lib/libc-2.19-2014.04.so" "$root/lib/libc.so.6"
cp "$stock/lib/ld-2.19-2014.04.so" "$root/lib/ld-linux-armhf.so.3"
cp "$stock/usr/lib/libisc.so" "$root/lib/"
cp "$work"/wireless-regdb-2026.09.03/regulatory.db{,.p7s} "$root/lib/firmware/"
cp "$here/guest-init" "$root/init"
cp "$kernel"/arch/arm/boot/{zImage,dts/arm/vexpress-v2p-ca9.dtb} "$out/"
# Account for the package's zImage field independently from the much larger
# raw NOR partition. This is a size check only. No AVH bytes are written.
limit=$((0x225ea00 - 0x1f02c00))
bytes=$(stat -c '%s' "$out/zImage")
printf 'zImage_bytes=%d\nstock_slot_bytes=%d\nremaining_bytes=%d\n' \
    "$bytes" "$limit" "$((limit - bytes))" | tee "$out/size.txt"
cp "$kernel/.config" "$out/kernel.config"
cp "$kernel/Module.symvers" "$out/"
while read -r object; do
    module=${object%.o}.ko
    [[ -f $kernel/$module && ! -e $root/lib/${module##*/} ]]
    install -m644 "$kernel/$module" "$root/lib/"
done < "$kernel/modules.order"
"$here/radio.sh" "$kernel" "$work" "$root"
"$here/isc/build.sh" "$root" "$kernel" "$work/isc" "$stock"
for component in pcm vpu; do
    mkdir "$work/$component"
    cp "$here/$component/"{Makefile,*.c} "$work/$component/"
    make -s -C "$kernel" ARCH=arm LLVM=1 M="$work/$component" \
        KBUILD_EXTRA_SYMBOLS="$work/isc/Module.symvers" modules
    install -m644 "$work/$component/"*.ko "$root/lib/"
    "$here/$component/build-test.sh" "$root" "$stock"
done
"$here/usb/build.sh" "$root" "$kernel" "$stock"
"$here/i2c/build.sh" "$root" "$kernel" "$stock" "$avh"
"$here/aoa/build.sh" "$root" "$kernel" "$work/aoa" "$avh"
for module in "$root"/lib/*.ko; do
    llvm-strip --strip-debug "$module"
    llvm-readelf -h "$module" | grep -E 'Machine: +ARM$' >/dev/null
    strings "$module" | grep '^vermagic=6.18.71-avh-lab ' >/dev/null
    printf '%s\n' "${module##*/}"
done > "$out/modules.txt"
"$here/inventory.sh" "$stock" "$root" "$out" "$kernel" > "$out/driver-coverage.tsv"
(
    cd "$root"
    # Stable ordering, timestamps, numeric ownership and inode numbers.
    find . -exec touch -h -d @1798019100 {} +
    find . -print0 | LC_ALL=C sort -z | cpio --reproducible --null --quiet -o \
        -H newc --owner 0:0 | gzip -n > "$out/lab.cpio.gz"
)
