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
dtb=vexpress-v2p-ca9.dtb
extra=
gerda_devices=()
[[ $# -le 2 && ( $# -le 1 || $2 == --gerda ) ]] || exit 2
if [[ -f SHA256SUMS ]]; then
    sha256sum --quiet -c SHA256SUMS
    log=replay.log
fi
if [[ ${2:-} == --gerda ]]; then
    dtb=board/gerda-vm.dtb
    [[ -s $dtb ]] || { echo "Rebuild the Linux 6 lab for the Gerda drivers" >&2; exit 1; }
    log=gerda-$log
    extra=" avh_gerda_vm=1"
    scratch=$(mktemp -d "${TMPDIR:-/tmp}/avh-gerda.XXXXXXXX")
    trap 'rm -rf -- "$scratch"' EXIT
    stock=$repo/firmware/CVJ2791-G.avh
    echo "f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269  $stock" | sha256sum -c --quiet -
    source "$repo/drivers/lts/board/vm.sh"
    gerda_vm_devices "$scratch" "$stock" 0x225f400
fi
# timeout creates a background process group. Let the serial console write
# the boot log without accessing the invoking terminal and stopping QEMU.
timeout 240 "$qemu" -M vexpress-a9 -cpu cortex-a9 -smp 2 -m 256M \
    -display none -serial stdio -monitor none -no-reboot -audio none \
    -nic hubport,hubid=0,model=lan9118,mac=02:00:00:00:00:01 \
    -object rng-random,filename=/dev/urandom,id=avhrng -device virtio-rng-device,rng=avhrng \
    "${gerda_devices[@]}" -kernel zImage -dtb "$dtb" -initrd lab.cpio.gz \
    -append "console=ttyAMA0 loglevel=4 fbcon=map:9 maxcpus=2 rdinit=/init LD_LIBRARY_PATH=/lib panic=1 avh_lts_vm=1$extra" \
    </dev/null 2>&1 | stdbuf -oL tr -d '\r\000' | tee "$log"
if [[ ${2:-} == --gerda ]]; then
    grep -Fxq AVH-GERDA-DRIVERS-PASS "$log"
    grep -Fxq AVH-PCM-RESERVED-PASS "$log"
    grep -Fxq AVH-ISC-RESERVED-PASS "$log"
    grep -Fxq AVH-VPU-RESERVED-PASS "$log"
fi
required=(
    ISC-MESSAGES ISC-HANDOFF ISC-SLOT ISC-IPC ISC-ROLLBACK ISC-EXIT ISC-COPYOUT ISC-MEMORY ISC-MAP-GUARD ISC-IRQ ISC-RELOAD ISC-COM
    PCM AUDIO24 AUDIO-BRIDGE PHONE-AUDIO PHONE-XRUN PHONE-ALSA
    AA-REJECT AA-SESSION AA-PHONE-HOME CP-DISCOVERY CP-MEDIA
    VPU VPU-AVC VPU-OMX VPU-GST VPU-SOFTWARE VPU-STREAM VPU-RESTART VPU-IRQ VPU-RECOVERY VPU-RELOAD
    I2C I2C-IO I2C-TIMER I2C-CONTROL I2C-IRQ I2C-RECOVERY I2C-PM I2C-PLATFORM I2C-RELOAD
    LTS-DEPENDENCIES IO-MODULES
    UDC UDC-IRQ UDC-IAP2 UDC-NCM-DATA UDC-NCM-RELEASE UAC2 USB
    AOA AOA-PM AOA-HALT AA-USB LTS-RADIOS LTS-MODULES
)
for marker in "${required[@]}"; do
    grep -Fxq "AVH-$marker-PASS" "$log" || {
        echo "Missing AVH-$marker-PASS. Check $log and rebuild the lab with ./build.sh linux-6." >&2
        exit 1
    }
done
# Require sustained AVC submission before and after the VPU module reload.
[[ $(grep -Fxc AVH-VPU-STREAM-PASS "$log") -eq 2 ]]
# Require the actual cable session's PCM output, never an earlier loopback.
awk '/^AVH-AOA-PASS$/{start=1} start && /^mode=android-auto frames=513 bytes=2052 fnv1a32=caf76982$/{audio=1}
     /^AVH-AA-USB-PASS$/{if (!audio) exit 1; done=1} END{if (!done) exit 1}' "$log"
if grep -Eq 'AVH-LTS-FAIL|Kernel panic|Internal error:|Unhandled fault:|BUG:|Oops:|WARNING: CPU:|Unknown symbol|trace_printk\(\) being used|failed to load regulatory.db' "$log"; then exit 1; fi
