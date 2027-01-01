#!/usr/bin/env bash
# SPDX-License-Identifier: LGPL-2.1-or-later
# Compare a single deployed ARM sink and one temporary guest on two kernels.
set -euo pipefail
export LC_ALL=C
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../../.." && pwd)
if (( $# > 3 )); then
    echo "Usage: $0 [LINUX3_DIR [LINUX6_DIR [AVH_VIDEO_SINK]]]" >&2
    exit 2
fi
kernels=("$(realpath "${1:-$repo/out/vm}")" "$(realpath "${2:-$repo/out/lts}")")
sink=${3:-}
if [[ -n $sink ]]; then sink=$(realpath "$sink"); fi
runs=${AVH_RUNS:-3}
cores=${AVH_BENCH_CPUS:-2}
[[ $runs =~ ^[1-9][0-9]?$ ]] || { echo 'AVH_RUNS must be 1..99' >&2; exit 2; }
[[ $cores == 1 || $cores == 2 ]] || { echo 'AVH_BENCH_CPUS must be 1 or 2' >&2; exit 2; }
for kernel in "${kernels[@]}"; do
    for name in zImage vexpress-v2p-ca9.dtb; do
        [[ -s $kernel/$name ]] || { echo "Missing $kernel/$name" >&2; exit 2; }
    done
done
cd "$repo"
source tools/bench-jobs.sh
export PATH="$repo/tools/bin:$repo/tools/qemu:$PATH"
work=$(mktemp -d "${TMPDIR:-/tmp}/avh-sustained.XXXXXXXX")
work=$(realpath "$work")
trap 'rm -rf -- "$work"' EXIT
dest=${AVH_VIDEO_RESULTS:-$repo/out}
mkdir -p "$dest"
results=$(mktemp -d "$(realpath "$dest")/video-sustained.XXXXXXXX")
echo "Video results: $results"
guest=$work/guest
stock=$work/stock
mkdir -p "$guest"/{bin,lib,dev,proc,plugins}
if [[ -z $sink ]]; then
    # Read only the installed executable. The guest payload stays unchanged.
    gzip -dc "${kernels[1]}/lab.cpio.gz" |
        cpio --quiet -i --to-stdout bin/avh-video-sink ./bin/avh-video-sink > "$work/sink"
    sink=$work/sink
fi
[[ -s $sink ]] || { echo "Missing avh-video-sink in the Linux 6 guest" >&2; exit 2; }
llvm-readelf -h "$sink" | grep 'Machine: *ARM' >/dev/null
llvm-readelf -A "$sink" | grep -A1 CPU_unaligned_access | grep 'Not Permitted' >/dev/null
if llvm-readelf -l "$sink" | grep INTERP >/dev/null; then
    echo "Expected a static ARM sink" >&2
    exit 2
fi
install -m755 "$sink" "$guest/bin/avh-video-sink"

avh=firmware/CVJ2791-G.avh
echo "f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269  $avh" | sha256sum --quiet -c -
manifest=$here/../../vpu/gst.sha256
mapfile -t inputs < <(awk '{print $2}' "$manifest")
LD_LIBRARY_PATH="$repo/tools/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
    unsquashfs -no-progress -processors 2 -o $((0x225f400)) -d "$stock" "$avh" \
    bin/busybox lib/{ld,libc,librt,libpthread,libm,libdl}-2.19-2014.04.so \
    lib/libgcc_s.so.1 usr/lib/libglib-2.0.so.0.4200.0 "${inputs[@]}" >/dev/null
(cd "$stock" && sha256sum --quiet -c "$manifest")
install -m755 "$stock/bin/busybox" "$guest/bin/"
ln -s busybox "$guest/bin/sh"
install -m755 "$stock/lib/ld-2.19-2014.04.so" "$guest/lib/ld-linux-armhf.so.3"
for soname in libc.so.6 librt.so.1 libpthread.so.0 libm.so.6 libdl.so.2; do
    install -m755 "$stock/lib/${soname%%.*}-2.19-2014.04.so" "$guest/lib/$soname"
done
install -m755 "$stock/lib/libgcc_s.so.1" "$guest/lib/"
for file in usr/lib/libglib-2.0.so.0.4200.0 "${inputs[@]}"; do
    name=${file##*/}
    case "$file" in
        usr/lib/gstreamer-0.10/*) install -m755 "$stock/$file" "$guest/plugins/" ;;
        *) install -m755 "$stock/$file" "$guest/lib/${name%.*.*}" ;;
    esac
done

cc=(clang --target=armv7-linux-gnueabihf -march=armv7-a -mno-unaligned-access -O2 -fPIC
    -fuse-ld=lld -Wall -Wextra -Werror -nostdlib -fno-stack-protector
    -Wl,--dynamic-linker=/lib/ld-linux-armhf.so.3 -Wl,-z,noexecstack)
"${cc[@]}" "$here/sustained.c" "$guest/lib/"{libc.so.6,librt.so.1} -o "$guest/bin/run" &
controller=$!
"${cc[@]}" -DSTOCK_PARSER "$here/sustained.c" "$guest/lib/"lib{gstapp-0.10,gstreamer-0.10}.so.0 \
    "$guest/lib/"{libc.so.6,libgcc_s.so.1} -o "$guest/bin/parser" &
parser=$!
# Keep one deterministic encoder thread for identical packets across kernels.
ffmpeg -nostdin -v error -y -f lavfi -i testsrc2=size=840x480:rate=60 \
    -frames:v 120 -pix_fmt yuv420p -c:v libx264 -threads 1 -preset medium \
    -profile:v high -level:v 3.1 -tune zerolatency -bf 0 -g 60 -keyint_min 60 -sc_threshold 0 \
    -x264-params 'repeat-headers=1:annexb=1:aud=1' -f h264 "$guest/clip.h264"
wait "$controller"
wait "$parser"
python3 "$here/sustained.py" fixture "$guest" "$results"
cat > "$guest/init" <<'GUEST'
#!/bin/sh
set -eu
export PATH=/bin
/bin/busybox mount -t devtmpfs devtmpfs /dev
exec </dev/console >/dev/console 2>&1
trap 'busybox poweroff -f' EXIT
busybox mount -t proc proc /proc
echo "AVH-VIDEO-KERNEL $(busybox uname -r) $(busybox grep -c '^processor' /proc/cpuinfo)"
if busybox grep -qw avh_video_gst_first=1 /proc/cmdline; then echo 1 >/gst-first; fi
/bin/run
GUEST
chmod +x "$guest/init"
(cd "$guest"; find . -print0 | sort -z | cpio --quiet --null -o -H newc --owner 0:0 |
    gzip -1 > "$work/video.gz")
qemu_lib="$repo/tools/qemu/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
{
    echo "runs=$runs"
    echo "requested_cpus=$cores"
    LD_LIBRARY_PATH="$qemu_lib" qemu-system-arm --version
    ffmpeg -version | sed -n '1p'
    sha256sum "$guest"/{clip.h264,bin/avh-video-sink} "$here"/sustained.{c,py,sh}
    for kernel in "${kernels[@]}"; do
        sha256sum "$kernel"/{zImage,vexpress-v2p-ca9.dtb}
    done
} > "$results/inputs.txt"
video_trial() {
    local i=$1
    local pair=$((i / 2)) idx=$((i % 2))
    local kernel=${kernels[idx]} log="$results/guest-$pair-$idx.log"
    LD_LIBRARY_PATH="$qemu_lib" timeout 90 qemu-system-arm \
        -M vexpress-a9 -cpu cortex-a9 -smp 2 -m 256M \
        -display none -serial stdio -monitor none -nic none -audio none -no-reboot \
        -kernel "$kernel/zImage" -dtb "$kernel/vexpress-v2p-ca9.dtb" -initrd "$work/video.gz" \
        -append "console=ttyAMA0 loglevel=4 fbcon=map:9 maxcpus=$cores rdinit=/init LD_LIBRARY_PATH=/lib panic=1 avh_video_gst_first=$((pair % 2))" \
        </dev/null 2>&1 | tr -d '\000\r' > "$log"
    grep -Fxq AVH-VIDEO-SUSTAINED-PASS "$log" || { tail -20 "$log" >&2; return 1; }
}
bench_pool "$results" "$((2 * runs))" "$cores" 'Sustained H.264 guest' video_trial
python3 "$here/sustained.py" report "$results" "$runs" "$cores"
