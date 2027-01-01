#!/usr/bin/env bash
# Run the same ARM decoder, stock ALSA library and music DSP on both kernels.
# Each ALSA output is a raw file on the temporary guest filesystem.
set -euo pipefail
export LC_ALL=C
if (( $# > 2 )); then
    echo "Usage: $0 [LTS_DIRECTORY [VM_DIRECTORY]]" >&2
    exit 2
fi
repo=$(cd "$(dirname "$0")/../../.." && pwd)
lab=$(realpath "${1:-$repo/out/lts}")
vm=$(realpath "${2:-$repo/out/vm}")
for dir in "$lab" "$vm"; do
    [[ -s $dir/zImage && -s $dir/vexpress-v2p-ca9.dtb ]] || {
        echo "Missing ARM kernel or device tree in $dir" >&2
        exit 1
    }
done
(cd "$lab" && sha256sum --quiet -c SHA256SUMS)
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
mkdir -p "$work/root"/{tmp,run,dev,proc,sys}
(
    cd "$work/root"
    gzip -dc "$lab/lab.cpio.gz" | cpio -idm --quiet --no-absolute-filenames \
        bin/{busybox,sh,avh-audio,music-test} audio24/{expected,frame,settings.json} \
        lib/{ld-linux-armhf.so.3,libc.so.6,libpthread.so.0,libm.so.6,libdl.so.2,librt.so.1} \
        lib/{libisc.so,libasound.so.2,libavh_dap.so}
    [[ -x bin/music-test ]] || { echo 'Rebuild the lab with ./build.sh linux-6.' >&2; exit 1; }
    cat >audio24/file.conf <<'ALSA'
pcm.hw {
    @args [ CARD DEV ]
    @args.CARD { type integer }
    @args.DEV { type integer }
    type file
    slave.pcm { type null }
    file "/tmp/audio24.raw"
    format "raw"
}
ALSA
    cat >init <<'GUEST'
#!/bin/sh
set -eu
export PATH=/bin
/bin/busybox mount -t devtmpfs devtmpfs /dev
exec </dev/console >/dev/console 2>&1
trap 'echo AVH-MUSIC-FILE-FAIL; busybox poweroff -f' EXIT
busybox mount -t proc proc /proc
busybox mount -t sysfs sysfs /sys
busybox grep -q 'arm,vexpress,v2p-ca9' /proc/device-tree/compatible
/bin/avh-audio airplay /audio24/settings.json alac24 48000 stereo24 \
    </audio24/frame >/tmp/audio24.pcm
busybox cmp /audio24/expected /tmp/audio24.pcm
for mode in flat delay; do
    LD_PRELOAD=/lib/libavh_dap.so ALSA_CONFIG_PATH=/audio24/file.conf /bin/music-test file "$mode"
    busybox mv /tmp/audio24.raw "/tmp/$mode.raw"
done
busybox sha256sum /tmp/flat.raw /tmp/delay.raw
echo "AVH-MUSIC-FILE-PASS $(busybox uname -r)"
trap - EXIT
busybox poweroff -f
GUEST
    chmod +x init
    find . -print0 | LC_ALL=C sort -z | cpio --reproducible -0o --quiet -H newc --owner 0:0 | gzip -n >"$work/init.gz"
)
qemu=qemu-system-arm
if [[ -x $repo/tools/qemu/qemu-system-arm ]]; then
    qemu="$repo/tools/qemu/qemu-system-arm"
    export LD_LIBRARY_PATH="$repo/tools/qemu/lib"
fi
run() {
    local dir=$1 version=$2 log=$work/$2.log
    timeout 60 "$qemu" -M vexpress-a9 -cpu cortex-a9 -smp 2 -m 256M \
        -display none -serial stdio -monitor none -nic none -no-reboot -audio none \
        -kernel "$dir/zImage" -dtb "$dir/vexpress-v2p-ca9.dtb" -initrd "$work/init.gz" \
        -append 'console=ttyAMA0 loglevel=4 maxcpus=2 rdinit=/init LD_LIBRARY_PATH=/lib panic=1' \
        </dev/null 2>&1 | tr -d '\r\000' | tee "$log"
    grep -Fxq "AVH-MUSIC-FILE-PASS $version" "$log"
    if grep -Eq 'AVH-MUSIC-FILE-FAIL|Kernel panic|Internal error:|Unhandled fault:|BUG:|Oops:|WARNING: CPU:' "$log"; then
        exit 1
    fi
    grep -E '^[0-9a-f]{64}  /tmp/(flat|delay)\.raw$' "$log" >"$log.hashes"
    [[ $(wc -l <"$log.hashes") == 2 ]]
}
# The initramfs is immutable and each guest owns its log and output files.
. "$repo/drivers/lts/jobs.sh"
avh_logs=$work
trap 'avh_stop; exit 130' INT TERM HUP
avh_start music-3 run "$vm" 3.14.19
avh_start music-6 run "$lab" 6.18.71-avh-lab
avh_join
trap - INT TERM HUP
diff -u "$work/3.14.19.log.hashes" "$work/6.18.71-avh-lab.log.hashes"
echo 'Both kernels emitted identical S24_LE through stock ALSA and the music DSP.'
