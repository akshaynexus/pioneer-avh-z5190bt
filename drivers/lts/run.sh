#!/usr/bin/env bash
set -euo pipefail
repo=$(cd "$(dirname "$0")/../.." && pwd)
out=${1:-"$repo/out/lts"}
qemu=qemu-system-arm
if [[ -x $repo/tools/qemu/qemu-system-arm ]]; then
    qemu="$repo/tools/qemu/qemu-system-arm"
    export LD_LIBRARY_PATH="$repo/tools/qemu/lib"
fi
cd "$out"
log=boot.log
if [[ -f SHA256SUMS ]]; then
    sha256sum --quiet -c SHA256SUMS
    log=replay.log
fi
timeout 100 "$qemu" -M vexpress-a9 -cpu cortex-a9 -smp 2 -m 256M \
    -display none -serial stdio -monitor none -nic none -no-reboot -audio none \
    -kernel zImage -dtb vexpress-v2p-ca9.dtb -initrd lab.cpio.gz \
    -append 'console=ttyAMA0 loglevel=4 maxcpus=2 rdinit=/init LD_LIBRARY_PATH=/lib panic=1 avh_lts_vm=1' \
    2>&1 | stdbuf -oL tr -d '\r\000' | tee "$log"
for marker in ISC-MESSAGES ISC-MEMORY PCM VPU I2C UDC USB AOA LTS-RADIOS LTS-MODULES; do
    grep -Fxq "AVH-$marker-PASS" "$log"
done
if grep -Eq 'AVH-LTS-FAIL|Kernel panic|Internal error:|Unhandled fault:|BUG:|Oops:|WARNING: CPU:|Unknown symbol|trace_printk\(\) being used|failed to load regulatory.db' "$log"; then exit 1; fi
