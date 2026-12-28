#!/usr/bin/env bash
# QEMU board only, no host network, physical device passthrough or persistent writes.
set -euo pipefail
cd "$(dirname "$0")/.."
bin=qemu-system-arm
if [[ -x tools/qemu/qemu-system-arm ]]; then
    bin=tools/qemu/qemu-system-arm
    export LD_LIBRARY_PATH="$PWD/tools/qemu/lib"
fi
if [[ ${1:-} == --interactive ]]; then
    work=${2:?Missing private directory}
    [[ "$work" =~ ^/tmp/avh-boot\.[[:alnum:]]{8}$ && -O $work && ! -L $work && -S $work/display.sock ]]
    disk=$work/runtime
    [[ -f $disk && -O $disk && ! -L $disk ]]
else
    work=$(mktemp -d /tmp/avh-vexpress.XXXXXXXX)
    disk="$work/runtime"
    trap 'rm -rf -- "$work"' EXIT
fi
args="console=ttyAMA0,115200 loglevel=2 root=/dev/mmcblk0 rootfstype=squashfs ro rootwait panic=1 nohz=off video=vfb:840x480-16 fbcon=map:9 mac80211_hwsim.radios=3 mac80211_hwsim.regtest=5 init=/opt/avh-lab/wireless virtual-test"
extra=()
if [[ ${AVH_VM_DEBUG:-0} == 1 ]];then
    args="${args/loglevel=2/loglevel=7} printk.time=1"
fi
# Use the 100 Hz periodic clock for this VExpress guest. Its Linux 3.14
# dummy timer cannot reliably wake the single virtual CPU from tickless idle.
timing=(-rtc clock=vm)
log=out/vm/boot.log
marker='AVH-LAB PASS'
case ${1:-} in
    '') cp out/avh-lab.squashfs "$disk";;
    --interactive)
        # The viewer owns the snapshot and the lifetime of this process.
        args="${args% init=*} init=init rdinit=/init avh_container_test=1 avh_panel_boot=1 avh_live=1"
        exec "$bin" "${timing[@]}" -M vexpress-a9 -cpu cortex-a9 -smp 1 -m 256M \
            -display none -net none -monitor none -serial "file:$work/boot.log" -no-reboot -audio none \
            -kernel out/vm/zImage -dtb out/vm/vexpress-v2p-ca9.dtb -initrd out/vm/bench-init.cpio.gz \
            -chardev "socket,id=panel,path=$work/display.sock" -device virtio-serial-device \
            -device virtserialport,chardev=panel,name=avh.material,nr=1 -append "$args" \
            -drive "if=sd,format=raw,file=$disk,snapshot=on"
        ;;
    --container|--startup|--trial)
        # Isolate the slot in the actual update file. No virtual U-Boot or
        # access to a vehicle, bootloader, updater, or physical storage.
        image=out/experimental-container/CVJ2791-G.avh
        if [[ $1 == --trial ]];then
            [[ $# -eq 3 && ( $2 == stock || $2 == material ) && -O $3 && -f $3 && ! -L $3 ]]
            image=$3
            [[ $(stat -c %s "$image") == 56409088 ]]
        fi
        dd if="$image" bs=512 skip=$((0x225f400/512)) count=$((0x12ec000/512)) status=none of="$disk"
        extra=(-initrd out/vm/bench-init.cpio.gz)
        args="$args rdinit=/init avh_container_test=1"
        log=out/vm/container.log
        if [[ $1 == --startup || $1 == --trial ]]; then
            args="${args% init=*} init=init rdinit=/init avh_container_test=1 avh_panel_boot=1"
            extra+=("${timing[@]}")
            log=out/vm/startup.log
            marker='AVH-BOOT PASS'
            if [[ $1 == --trial ]];then
                log="$work/trial.log"
                if [[ $2 == stock ]];then
                    args="$args avh_stock_boot=1"
                    marker='AVH-STOCK PASS'
                fi
            fi
        fi
        ;;
    *) echo 'Expected --startup, --container, --trial KIND IMAGE or no argument' >&2;exit 2;;
esac
truncate -s 32M "$disk"
# Software rendering plus two live PCM paths can take over 90 s under TCG.
# Guest handshakes keep their independent timeouts and required milestones.
timeout 210 "$bin" -M vexpress-a9 -cpu cortex-a9 -smp 1 -m 256M \
    -display none -net none -monitor none -serial stdio -no-reboot -audio none \
    "${extra[@]}" -kernel out/vm/zImage -dtb out/vm/vexpress-v2p-ca9.dtb -append "$args" \
    -drive "if=sd,format=raw,file=$disk,snapshot=on" 2>&1 | stdbuf -oL tr -d '\r\000' | tee "$log"
grep -qxF "$marker" "$log"
if [[ ${1:-} == --trial ]];then
    grep -Fq 'AVH-BOOT original Panasonic init handed off to BusyBox on read-only AVH root' "$log"
    if [[ $2 == stock ]];then
        grep -Fq 'AVH-STOCK original rcS completed without the Material service' "$log"
        ! grep -q 'rcS launched the installed Material service' "$log" || exit 1
    else
        grep -Fq 'AVH-BOOT rcS launched the installed Material service on Home' "$log"
        grep -Fq 'AVH-BOOT packaged stop hook released the panel' "$log"
    fi
fi
