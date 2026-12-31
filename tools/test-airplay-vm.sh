#!/usr/bin/env bash
# Run synthetic stereo frames through the ARM decoder on one or more VExpress
# kernels. Only ephemeral initramfs data is supplied to QEMU. No disks or NICs.
set -euo pipefail
cd "$(dirname "$0")/.."
if (( $# < 2 )); then
    echo "Usage: $0 ARM_AUDIO_BINARY KERNEL_DIR [KERNEL_DIR...]" >&2
    exit 2
fi
target=${CARGO_TARGET_DIR:-target}
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
root=$work/root
avh=firmware/CVJ2791-G.avh
echo "f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269  $avh" | sha256sum -c -
export PATH="$PWD/tools/bin:$PWD/tools/qemu:$PATH"
unsquashfs -no-progress -processors 2 -o $((0x225f400)) -d "$root" "$avh" \
    bin/busybox lib/{ld,libc}-2.19-2014.04.so
ln -s busybox "$root/bin/sh"
ln -s libc-2.19-2014.04.so "$root/lib/libc.so.6"
ln -s ld-2.19-2014.04.so "$root/lib/ld-linux-armhf.so.3"
mkdir -p "$root"/{tmp,proc,dev}
tools/test-airplay.sh "$target/debug/avh-audio" "$root/data"
cp fixtures/avh-settings.json "$root/config.json"
install -m755 "$1" "$root/avh-audio"
shift
cat > "$root/init" <<'GUEST'
#!/bin/sh
export PATH=/bin
set -eu
busybox mount -t devtmpfs devtmpfs /dev
exec </dev/console >/dev/console 2>&1
trap 'echo AUDIO-FAIL; busybox poweroff -f' EXIT
busybox mount -t proc proc /proc
busybox uname -r
for rate in 44100 48000; do
    for fmt in alac16 alac24 aac-lc; do
        /avh-audio airplay /config.json "$fmt" "$rate" stereo < /data/$fmt.$rate > /tmp/music
        expect=1408
        if [ "$fmt" = aac-lc ]; then expect=16384; fi
        [ "$(busybox wc -c </tmp/music)" -eq "$expect" ]
        echo "PCM $fmt $rate $expect $(busybox md5sum /tmp/music)"
    done
done
echo AUDIO-PASS
trap - EXIT
busybox poweroff -f
GUEST
chmod +x "$root/init"
(cd "$root"; find . -print0 | cpio --null -o -H newc --owner 0:0 --quiet) | gzip -1 >"$work/guest.gz"
for kernel in "$@"; do
    LD_LIBRARY_PATH="$PWD/tools/qemu/lib" timeout 65 qemu-system-arm \
        -M vexpress-a9 -cpu cortex-a9 -smp 2 -m 256M \
        -display none -serial stdio -monitor none -nic none -no-reboot -audio none \
        -kernel "$kernel/zImage" -dtb "$kernel/vexpress-v2p-ca9.dtb" -initrd "$work/guest.gz" \
        -append 'console=ttyAMA0 loglevel=4 maxcpus=2 rdinit=/init LD_LIBRARY_PATH=/lib panic=1' \
        </dev/null 2>&1 | tr -d '\r\000' | tee "$work/log"
    grep -Fxq AUDIO-PASS "$work/log"
    grep '^PCM ' "$work/log" > "$work/result"
    [[ $(wc -l < "$work/result") == 6 ]]
    if [[ -f $work/reference ]]; then
        diff -u "$work/reference" "$work/result"
    else
        cp "$work/result" "$work/reference"
    fi
done
