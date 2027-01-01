#!/usr/bin/env bash
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
guest=$1 stock=$2
mkdir -p "$guest/bin" "$guest/lib"
echo "68c4bc08b99b777f4cb1425627dd0105602618608c24284ad141ce52921ffa25  $stock/lib/modules/3.14.19/extra/vpu.ko" | sha256sum -c -
echo "fec06d697a3e640ec190f6ca0b8a26a40a5d5c274deddb30801ffd80163c8b6a  $stock/usr/lib/libvpu.so.0.0.0" | sha256sum -c -
gst=$stock/usr/lib/gstreamer-0.10/libgstomx.so
screen=$stock/usr/lib/libScreenStream.so
sha256sum --quiet -c - <<EOF
987d7f5832c86d6a902f69cf6cef51638d755cf425406d8ef01def4aa91c791a  $screen
b87756490ede81b869b42a60e34a00a6cf7a52c18aebb9fb93ad0f325556d2be  $gst
521e69a1acab69ddf817f5fb4e794aad8ea37b80752446f7e98523e9082bdd0b  $stock/usr/lib/libomxvpu.so.0.0.0
7624c7630f0a0cef2e22213c411f0a1421c3b1eea92b83c48de0bf9aa02a367a  $stock/usr/lib/libomxil-bellagio.so.0.0.0
ee65e788b148d76e55ba47241f96312f27e872fcaa061e7a0ebc9ebeef58bbc0  $stock/usr/lib/libcom.so
4aca692095238872f34e73897aa35ef469f209620fbf696aabb7f4df23fd1fc3  $stock/usr/lib/libglib-2.0.so.0.4200.0
abebfa6c2589fca1093ebaa5ab256aeb3d515d2fdb384c4f97072eb6055c2473  $stock/lib/libgcc_s.so.1
a57694b069e3cd229348e65602924f0abb22a3beca0485f0dfe38f8cd4850ff7  $stock/.omxregister
EOF
# GST 0.10's first factory record at .data+4 points into .rodata.
printf '\x00\x18\x01\x00\x0c\x18\x01\x00\x24\x18\x01\x00' |
    cmp - <(dd if="$gst" bs=1 skip=$((0x14db0)) count=12 status=none)
printf 'omx_h264dec\0libomxil-bellagio.so.0\0\0OMX.vpu.video_decoder.avc\0' |
    cmp - <(dd if="$gst" bs=1 skip=$((0x11800)) count=62 status=none)
# ScreenStreamStart selects reordering off and 60/1 at the parser link.
# ScreenStreamProcessData packs width << 16 | height for resolution_size.
printf 'appsrc\0queue\0h264parse\0omx_h264dec\0decoder\0omx_videosink\0reorder_disable\0video/x-h264\0framerate\0' |
    cmp - <(dd if="$screen" bs=1 skip=$((0x16d7)) count=96 status=none)
printf '\x01\x22' | cmp - <(dd if="$screen" bs=1 skip=$((0x1324)) count=2 status=none)
printf '\x3c\x23' | cmp - <(dd if="$screen" bs=1 skip=$((0x1372)) count=2 status=none)
printf '\x42\xea\x03\x42' | cmp - <(dd if="$screen" bs=1 skip=$((0x14b6)) count=4 status=none)
printf 'resolution_size\0' | cmp - <(dd if="$screen" bs=1 skip=$((0x178e)) count=16 status=none)
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
lib=$here/../../../tools/lib
llvm-objcopy --dump-section ".text=$work/text" "$stock/lib/modules/3.14.19/extra/vpu.ko" "$work/stock.o"
rustc --edition=2021 -L "$lib" -Dwarnings "$here/reference.rs" -o "$work/reference"
LD_LIBRARY_PATH="$lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
    "$work/reference" "$work/text" > "$work/vpu-vectors.h"
for lib in libvpu libomxil-bellagio; do
    install -m755 "$stock/usr/lib/$lib.so.0.0.0" "$guest/lib/$lib.so.0"
done
for name in libdl.so.2 librt.so.1 libpthread.so.0 libm.so.6; do
    install -m755 "$stock/lib/${name%%.*}-2.19-2014.04.so" "$guest/lib/$name"
done
clang --target=armv7-linux-gnueabihf -march=armv7-a -mno-unaligned-access -Os -fPIC -I"$work" \
    -fuse-ld=lld -Wall -Wextra -Werror -nostdlib -fno-stack-protector \
    -Wl,--dynamic-linker=/lib/ld-linux-armhf.so.3 -Wl,-z,noexecstack \
    "$here/vpu-test.c" "$here/avc-test.c" "$guest/lib/libvpu.so.0" "$guest/lib/libc.so.6" \
    -o "$guest/bin/vpu-test"

# Keep the vendor registry and additional libraries private to the child.
omx=$guest/vpu-omx
mkdir -p "$omx"
install -m755 "$stock/usr/lib/libomxvpu.so.0.0.0" "$omx/libomxvpu.so"
install -m755 "$stock/usr/lib/libglib-2.0.so.0.4200.0" "$omx/libglib-2.0.so.0"
install -m755 "$stock/usr/lib/libcom.so" "$stock/lib/libgcc_s.so.1" "$omx/"
sed -n '1s|^/usr/lib/|/vpu-omx/|p;2,3p' "$stock/.omxregister" > "$omx/registry"
# Verify the stock dependency set, and stage only the five plug-ins used
# by appsrc, h264parse, omx_h264dec and appsink (including the parser index).
(cd "$stock" && sha256sum --quiet -c "$here/gst.sha256")
mkdir -p "$omx/plugins"
install -m755 "$gst" "$omx/plugins/"
while read -r _ file; do
    name=${file##*/}
    case "$file" in
        usr/lib/gstreamer-0.10/*) install -m755 "$stock/$file" "$omx/plugins/" ;;
        *) install -m755 "$stock/$file" "$omx/${name%.*.*}" ;;
    esac
done < "$here/gst.sha256"

build_omx_probe() {
    local src=$1 binary=$2
    shift 2
    clang --target=armv7-linux-gnueabihf -march=armv7-a -mno-unaligned-access -Os -fPIC \
        -fuse-ld=lld -Wall -Wextra -Werror -nostdlib -fno-stack-protector \
        -Wl,--dynamic-linker=/lib/ld-linux-armhf.so.3 -Wl,-z,noexecstack \
        -Wl,--export-dynamic-symbol=open,--export-dynamic-symbol=mmap \
        "$here/$src" "$here/omx-vm.c" "$@" "$omx/libglib-2.0.so.0" \
        "$guest/lib/libvpu.so.0" "$guest/lib/libc.so.6" -o "$omx/$binary"
}
build_omx_probe omx-test.c test "$guest/lib/libomxil-bellagio.so.0" &
component=$!
build_omx_probe gst-test.c gst-test "$omx"/lib{gstapp-0.10,gstreamer-0.10,gobject-2.0}.so.0 &
parser=$!
rc=0
wait "$component" || rc=1
wait "$parser" || rc=1
exit "$rc"
