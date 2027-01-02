#!/usr/bin/env bash
# Build the emulator bundle from a firmware root directory.
# Usage: build.sh <unpacked firmware root> <musl headers> <output directory>
# LTS=<output of drivers/lts/build.sh> adds the Linux 6 kernel for LINUX=6 ./run.sh.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); top=$(cd "$here/../.." && pwd)
root=$(realpath "$1") musl=$(realpath "$2"); mkdir -p "$3"; out=$(realpath "$3")
work=$(mktemp -d "${TMPDIR:-/tmp}/avh-emu-XXXXXX"); trap 'rm -rf -- "$work"' EXIT
sys=$(rustc --print sysroot); lib=$sys/lib/rustlib/armv7-unknown-linux-musleabihf/lib; c=$lib/self-contained
lld=$(find "$sys" -name rust-lld | head -1)
echo 'void rust_eh_personality(void){}' > "$work/eh.c"
arm() { /usr/bin/clang --target=armv7-linux-musleabihf -O2 -Wall -nostdinc \
    -isystem "$(/usr/bin/clang -print-resource-dir)/include" -isystem "$musl" -c "$1" -o "$2"; }
arm "$work/eh.c" "$work/eh.o"
for t in attach relay aap-host; do
    arm "$here/$t.c" "$work/$t.o"
    "$lld" -flavor gnu -static -s -o "$work/$t" "$c/crt1.o" "$c/crti.o" "$work/$t.o" "$work/eh.o" \
        --start-group "$c/libc.a" "$lib"/libcompiler_builtins*.rlib "$c/libunwind.a" --end-group "$c/crtn.o"
done
# Loaded into Pioneer's Android Auto program, so both use the unit's C library.
# The firmware root may hold an older USB library than this source.
unit() {
    /usr/bin/clang --target=armv7a-linux-gnueabihf -march=armv7-a -mfpu=vfpv3-d16 -mfloat-abi=hard -mno-unaligned-access \
        -std=gnu11 -O2 -Wall -Wextra -Werror -fPIC -fvisibility=hidden -fno-unwind-tables -fno-asynchronous-unwind-tables -c "$1" -o "$work/$2.o"
    "$lld" -flavor gnu -shared -s -z relro -z max-page-size=0x1000 --hash-style=both -T "$top/linux-dap/avh_arm_glibc219.ld" \
        -soname "$2" -o "$work/$2" "$work/$2.o" "$root/lib/libdl.so.2" "$root/lib/libc.so.6" --as-needed "$root/lib/ld-linux-armhf.so.3"
}
unit "$here/aap-media.c" aap-media.so
unit "$top/linux-dap/avh_aap_bus.c" libavh_aap_bus.so
cp -r --reflink=auto "$root" "$work/root"
mkdir -p "$work/root/emu"
install -m755 "$here/init" "$work/root/init"
install -m755 "$work/attach" "$work/root/emu/attach"
install -m755 "$work/aap-host" "$work/aap-media.so" "$work/root/emu/"
extra=lib/modules/3.14.19/extra modules=$top/drivers/aic8800/out/rootfs/lib/modules/3.14.19/extra
if [[ -d $modules ]]; then cp "$modules"/*.ko "$work/root/$extra/"; fi
install -m755 "$work/libavh_aap_bus.so" "$work/root/usr/lib/avh/"
install -m755 "$work/relay" "$work/root/usr/bin/bluetooth"
(cd "$work/root"; find . -print0 | cpio --null --quiet -o -H newc --owner 0:0 | gzip -1) > "$out/init.gz"
cp "$top/out/vm-unit/"{zImage,vexpress-v2p-ca9.dtb} "$top/third_party/livi/sdp/AA.xml" "$here/run.sh" "$here/bluetooth.py" "$out/"
if [[ -n ${LTS:-} ]]; then
    # Linux 6 replaces the modules in the folder the firmware already uses.
    extra=$work/linux6/$extra; mkdir -p "$extra" "$work/lts" "$out/linux6"
    first=(virtio_ring virtio virtio_mmio virtio_net) mods=(usbip-core vhci-hcd cfg80211 aic_load_fw aic8800_fdrv)
    gzip -dc "$LTS/lab.cpio.gz" | (cd "$work/lts"; cpio -idu --quiet 'lib/*.ko')
    for m in "${first[@]}" "${mods[@]}"; do
        # LTS_EXTRA holds modules missing from an older Linux 6 build.
        from=$work/lts/lib/$m.ko; [[ -f $from ]] || from=${LTS_EXTRA:?Linux 6 build lacks $m}/$m.ko
        install -m644 "$from" "$extra/"
    done
    echo "${first[*]}" > "$extra/first"
    (cd "$work/linux6"; find . -print0 | cpio --null --quiet -o -H newc --owner 0:0 | gzip -9) > "$out/linux6/modules.gz"
    cp "$LTS/"{zImage,vexpress-v2p-ca9.dtb} "$out/linux6/"
fi
if [[ ! -s $out/controller.avh || -n ${NEW_WINDOW:-} ]]; then
    (cd "$top" && AVH_VM_KEEP=$out ./build.sh vm-test)
fi
(cd "$top" && source tools/firmware-vm.sh && build_firmware_vm "$out/controller" --layer 0)
cp -L "$top/tools/lib/libunicorn.so.2" "$out/"
cc -O2 -Wall -Wextra -o "$out/bridge" "$here/bridge.c" -lusb-1.0 -lpthread
cc -O2 -Wall -Wextra -o "$out/screen" "$here/screen.c" $(pkg-config --libs libavcodec libswscale libavutil sdl2)
echo "Emulator ready in $out"
