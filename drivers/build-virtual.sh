#!/usr/bin/env bash
# Compile two local BR/EDR radios for the isolated ARM guest. The BlueZ
# emulator is unmodified. Only the QEMU test init starts this component.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$here/sources" "$here/../out"
cd "$here/sources"
for url in https://cdn.kernel.org/pub/linux/bluetooth/bluez-5.79.tar.xz \
    https://musl.libc.org/releases/musl-1.2.6.tar.gz \
    https://cdn.kernel.org/pub/linux/kernel/v3.x/linux-3.14.19.tar.xz
do
    bash ../fetch-archive.sh "$url"
done
sha256sum --check ../VIRTUAL-SHA256SUMS
. "$here/parallel.sh"
work=$(mktemp -d "${TMPDIR:-/tmp}/avh-radios-XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
tar -xf linux-3.14.19.tar.xz -C "$work"
tar -xf bluez-5.79.tar.xz -C "$work"
tar -xf musl-1.2.6.tar.gz -C "$work"
cd "$work"
mkdir root obj
avh_make -s -C musl-1.2.6 ARCH=arm install-headers DESTDIR="$work/root" prefix=/usr
avh_make -s -C linux-3.14.19 ARCH=arm HOSTCFLAGS="-O2 -fcommon -std=gnu89" INSTALL_HDR_PATH="$work/root/usr" headers_install
cd bluez-5.79
avh_make -s -f "$here/bluez.mk" SYSROOT="$work/root" OBJ="$work/obj"
llvm-ar rcs ../obj/libbtvirt.a ../obj/*.o
cd "$here/.."
rustc "--remap-path-prefix=$(rustc --print sysroot)=/rust" --edition=2021 --target armv7-unknown-linux-musleabihf -Copt-level=s -Cpanic=abort \
    -Clinker=rust-lld -Cstrip=symbols -L "$work/obj" tools/radios.rs -o out/radios-armv7
