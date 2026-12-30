#!/usr/bin/env bash
# Run the real ARM 8.11 plug-ins without an AVH, display service or VPU.
set -euo pipefail
cd "$(dirname "$0")/.."
work=$(mktemp -d "${TMPDIR:-/tmp}/avh-video.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
avh=firmware/CVJ2791-G.avh
echo "f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269  $avh" | sha256sum --quiet -c -
root=$work/stock
lib=$root/usr/lib
PATH="$PWD/tools/bin:$PATH" LD_LIBRARY_PATH="$PWD/tools/lib" \
    unsquashfs -no-progress -processors 2 -o $((0x225f400)) -d "$root" "$avh" \
        lib usr/lib .omxregister >/dev/null
# Only register the factories exercised here. Other proprietary plug-ins
# can try to access board devices when a full registry scan loads them.
mkdir "$work/plugins"
cp "$lib"/gstreamer-0.10/libgst{app,coreelements,coreindexers,omx,videoparsersbad}.so "$work/plugins/"
build() {
    local file=$1 relocation=$2 output=$3
    shift 3
    rustc --edition=2021 --target armv7-unknown-linux-musleabihf \
        -Copt-level=s -Cpanic=abort --emit=obj --crate-type=lib -D warnings \
        -Crelocation-model="$relocation" --cfg avh_h264_only "$file" -o "$work/video.o"
    ld.lld -m armelf_linux_eabi --allow-shlib-undefined -z defs -z relro -z now \
        -s "$work/video.o" -L"$root/lib" -L"$lib" -l:libc-2.19-2014.04.so \
        -l:libgobject-2.0.so.0.4200.0 -l:libgstreamer-0.10.so.0.30.0 \
        -l:libgstapp-0.10.so.0.25.0 -l:libgcc_s.so.1 "$@" -o "$work/$output"
}
build receiver/platform/video.rs pic libavh-video.so -shared -soname libavh-video.so
build tools/video-check.rs static video-check --dynamic-linker=/lib/ld-linux-armhf.so.3 \
    -L"$work" -l:libavh-video.so
check() {
    (cd "$work" && timeout 15 env -i PATH="$PATH" qemu-arm -L "$root" \
        -E LD_LIBRARY_PATH="$work:$lib:$root/lib" -E HOME="$work" \
        -E G_DEBUG=fatal-criticals -E GST_REGISTRY="$work/registry-$1" \
        -E GST_REGISTRY_FORK=no -E GST_PLUGIN_SYSTEM_PATH="$work/plugins" \
        -E OMX_BELLAGIO_REGISTRY="$root/.omxregister" \
        -E BELLAGIO_SEARCH_PATH="$lib:$work/plugins" "$work/video-check")
}
check complete
mv "$work/plugins/libgstomx.so" "$work/"
rc=0
check missing-omx || rc=$?
# 40 + parser only. Both the decoder and the display sink must disappear.
[[ $rc == 41 ]]
echo "AVH H.264 ARM parser, stopped OMX graph, rollback and missing device/plugin checks passed"
