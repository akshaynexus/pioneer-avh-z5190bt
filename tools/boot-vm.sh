#!/usr/bin/env bash
# QEMU board only, no host network, physical device passthrough or persistent writes.
set -euo pipefail
cd "$(dirname "$0")/.."
bin=qemu-system-arm
if [[ -x tools/qemu/qemu-system-arm ]]; then
    bin=tools/qemu/qemu-system-arm
    export LD_LIBRARY_PATH="$PWD/tools/qemu/lib"
fi
if [[ ${1:-} == --interactive || ${1:-} == --panel-test ]]; then
    work=${2:?Missing private directory}
    [[ $work == /* && ${work%/*} == "${TMPDIR:-/tmp}" &&
       ${work##*/} =~ ^avh-boot\.[[:alnum:]]{8}$ && -O $work && ! -L $work ]]
    if [[ $1 == --interactive ]]; then
        [[ -S $work/display.sock ]]
    else
        [[ ${AVH_PANEL_KERNEL:-} == 3 || ${AVH_PANEL_KERNEL:-} == 6 ]]
    fi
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
# A fresh guest has no persistent entropy seed. Expose a read-only virtual
# RNG so getrandom can initialize before the system starts the UI and TLS.
entropy=(-object rng-random,filename=/dev/urandom,id=avhrng -device virtio-rng-device,rng=avhrng)
log=out/vm/boot.log
marker='AVH-LAB PASS'
kernel=out/vm
boot_image=zImage
storage=(-drive "if=sd,format=raw,file=$disk,snapshot=on")
gerda_storage() {
    dtb=board/gerda-vm.dtb
    [[ -s $kernel/$dtb ]] || { echo "Rebuild the Linux 6 lab for Gerda" >&2; exit 1; }
    source drivers/lts/board/vm.sh
    gerda_vm_devices "$work" "$disk" 0 "${1:-}"
    storage=("${gerda_devices[@]}")
}
dtb=vexpress-v2p-ca9.dtb
cores=1
case ${1:-} in
    '') cp out/avh-lab.squashfs "$disk";;
    --wireless-lts|--wireless-projection-lts)
        kernel=${AVH_LTS_DIR:-out/lts}
        (cd "$kernel" && sha256sum --quiet --check SHA256SUMS)
        log=out/vm/boot-lts.log
        # This long, mostly idle test can stall on the emulated A9 with
        # one-shot high-resolution timers. Use periodic ticks in this VM
        # only. Leave the kernel build and the CPU/DSP timing test untouched.
        cores=2
        cp out/avh-lab.squashfs "$disk"
        [[ $(stat -c %s "$disk") -le $((0x12ec000)) ]]
        # Append a separate initramfs member for this test. Load modules from
        # the LTS build before switching into the shared read-only filesystem.
        cp "$kernel/lab.cpio.gz" "$work/wireless.gz"
        mkdir "$work/root"
        install -m 755 drivers/lts/wireless-init.sh "$work/init"
        (
            cd "$work"
            touch -d @0 root init
            printf '%s\n' root init | cpio --reproducible --quiet -o -H newc --owner=0:0
        ) | gzip -n -1 >> "$work/wireless.gz"
        extra=(-initrd "$work/wireless.gz" "${entropy[@]}")
        args="console=ttyAMA0,115200 loglevel=4 maxcpus=2 nohz=off highres=off rdinit=/init avh_lts_wireless=1 panic=1 LD_LIBRARY_PATH=/lib init=/opt/avh-lab/wireless virtual-test"
        if [[ $1 == --wireless-projection-lts ]]; then
            log=out/vm/projection-lts.log
            args="${args/ init=/ avh_lts_projection=1 avh_lts_vm=1 init=}"
        fi
        if [[ ${2:-} == --gerda ]]; then
            truncate -s 32M "$disk"
            gerda_storage
            log=${log%-lts.log}-gerda.log
            args+=" avh_gerda_vm=1"
        elif [[ $# != 1 ]]; then exit 2; fi
        ;;
    --interactive|--panel-test)
        args="${args% init=*} init=init rdinit=/init avh_container_test=1 avh_panel_boot=1"
        initrd=out/vm/bench-init.cpio.gz
        if [[ -n ${AVH_PANEL_KERNEL:-} ]]; then
            # Match the VExpress core count, clock and RAM for both panels.
            initrd=out/vm/panel-init.cpio
            cores=2
            # The timed framebuffer guest requests high-resolution wakeups
            # for an absolute 60 Hz schedule. Log its actual clock resolution.
            # Keep the viewer and legacy regression case on their fixed clock.
            args="$args maxcpus=2 avh_panel_lab=1"
            if [[ $1 == --panel-test && ${AVH_PANEL_PACE:-0} == 1 ]]; then
                args="$args highres=on avh_panel_pace=1"
            else
                args="$args highres=off"
            fi
            if [[ $1 == --panel-test && ${AVH_PANEL_MOVES:-72} == 720 ]]; then
                args="$args avh_panel_endurance=1"
            fi
            if [[ ${AVH_PANEL_PROFILE:-0} == 1 ]]; then args="$args avh_panel_profile=1"; fi
            if [[ $AVH_PANEL_KERNEL == 6 && ${AVH_PANEL_RETAIN:-0} == 1 ]]; then args="$args avh_panel_retain=1"; fi
        fi
        if [[ ${AVH_PANEL_KERNEL:-3} == 6 ]]; then
            kernel=${AVH_LTS_DIR:-out/lts}
            (cd "$kernel" && sha256sum --quiet --check SHA256SUMS)
            # The same PID 1 and clients run on both kernels. Use the small
            # driver set here and exercise the complete lab independently.
            boot_image=vexpress.uImage
            timing+=("${entropy[@]}")
            # Raw newc members must start on four-byte boundaries. An
            # arbitrary gzip stream length does not preserve that alignment.
            gzip -dc "$kernel/panel.cpio.gz" > "$work/panel.cpio"
            cat "$initrd" >> "$work/panel.cpio"
            initrd="$work/panel.cpio"
            args="$args avh_lts_panel=1"
            # Keep the initial non-interactive stock startup check. Both
            # interactive boots use the chosen init, including outside tests.
            if [[ $1 == --interactive ]]; then
                case ${AVH_LTS_INIT:-native} in
                    native)
                        args+=" avh_lts_init=1"
                        if [[ ${AVH_PANEL_GERDA:-0} != 1 ]]; then
                            case ${AVH_LTS_STORAGE:-virtio} in
                                virtio)
                                    # Send requests straight to the read-only image.
                                    # Emulated PL181 otherwise transfers every word
                                    # through its MMIO FIFO. No writable host disk.
                                    args="${args//mmcblk0/vda}"
                                    storage=(-drive "if=none,id=rootfs,format=raw,file=$disk,readonly=on"
                                             -device virtio-blk-device,drive=rootfs)
                                    ;;
                                mmc) ;;
                                *) echo 'AVH_LTS_STORAGE must be virtio or mmc' >&2; exit 2 ;;
                            esac
                        fi
                        ;;
                    stock) ;;
                    *) echo "AVH_LTS_INIT must be native or stock" >&2; exit 2 ;;
                esac
            fi
            if [[ ${AVH_PANEL_GERDA:-0} == 1 ]]; then
                boot_image=zImage
                gerda_storage panel
                args="${args//mmcblk0/mtdblock1} avh_gerda_panel=1"
            fi
        fi
        if [[ $1 == --interactive ]]; then
            # The viewer owns the snapshot and the lifetime of this process.
            exec "$bin" "${timing[@]}" -M vexpress-a9 -cpu cortex-a9 -smp "$cores" -m 256M \
                -display none -net none -monitor none -serial "file:$work/boot.log" -no-reboot -audio none \
                -kernel "$kernel/$boot_image" -dtb "$kernel/$dtb" -initrd "$initrd" \
                -chardev "socket,id=panel,path=$work/display.sock" -device virtio-serial-device \
                -device virtserialport,chardev=panel,name=avh.material,nr=1 -append "$args avh_live=1" \
                "${storage[@]}"
        fi
        # Exercise actual guest framebuffer and uinput independent of the
        # desktop viewer, using a separate disposable virtual SD snapshot.
        extra=(-initrd "$initrd" "${timing[@]}")
        log="out/vm/panel-$AVH_PANEL_KERNEL.log"
        if [[ ${AVH_PANEL_GERDA:-0} == 1 ]]; then log=out/vm/panel-gerda.log; fi
        if [[ -n ${AVH_BENCH_CAPTURE:-} ]]; then log="$work/panel-check.log"; fi
        marker='AVH-BOOT PASS'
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
    *) echo 'Expected --startup, --container, --trial KIND IMAGE, --wireless-lts or no argument' >&2;exit 2;;
esac
if [[ ${1:-} == --startup ]]; then
    echo 'AVH-STEP 1/1 Stock startup boot'
fi
truncate -s 32M "$disk"
# Software rendering plus two live PCM paths can take over 90 s under TCG.
# Guest handshakes keep their independent timeouts and required milestones.
timeout 210 "$bin" -M vexpress-a9 -cpu cortex-a9 -smp "$cores" -m 256M \
    -display none -net none -monitor none -serial stdio -no-reboot -audio none \
    "${extra[@]}" -kernel "$kernel/$boot_image" -dtb "$kernel/$dtb" -append "$args" \
    "${storage[@]}" </dev/null 2>&1 | stdbuf -oL tr -d '\r\000' | tee "$log"
grep -qxF "$marker" "$log"
if [[ ${1:-} == --panel-test ]]; then
    release=3.14.19
    if [[ $AVH_PANEL_KERNEL == 6 ]]; then release=6.18.71-avh-lab; fi
    grep -Fxq "AVH-PANEL kernel $release" "$log"
    if [[ ${AVH_PANEL_GERDA:-0} == 1 ]]; then
        grep -Fxq 'AVH-PANEL cpus 1' "$log"
        grep -Fxq AVH-GERDA-PANEL-ROOT-PASS "$log"
    fi
    grep -Fxq 'AVH-BOOT original Panasonic init handed off to BusyBox on read-only AVH root' "$log"
    grep -Fxq 'AVH-BOOT virtual touch opened EQ and set bass to +2 dB' "$log"
    grep -Fxq 'AVH-BOOT suspend blocked input and output until resume' "$log"
    grep -Fxq 'AVH-BOOT packaged stop hook released the panel' "$log"
    if grep -Eq 'AVH-(LAB|BOOT) FAIL|Kernel panic|Internal error:|Unhandled fault:|BUG:|Oops:|WARNING: CPU:|Unknown symbol|invalid module format' "$log"; then exit 1; fi
fi
if [[ ${1:-} == --wireless-projection-lts ]]; then
    grep -Fxq 'mode=android-auto frames=513 bytes=2052 fnv1a32=caf76982' "$log"
    grep -Fxq 'Android Auto mutual TLS and service discovery passed' "$log"
    grep -Fxq 'Android Auto touch coordinates and next-track down/up verified' "$log"
    grep -Fxq AVH-PROJECTION-READINESS-PASS "$log"
    grep -Fxq AVH-MATERIAL-PROJECTION-INPUT-PASS "$log"
    [[ $(grep -Fxc 'AVH-PCM-PEER android-auto slots=2' "$log") == 2 ]]
    [[ $(grep -Fxc 'AVH-PCM-PEER carplay slots=2' "$log") == 1 ]]
    [[ $(grep -Fxc AVH-CP-MATERIAL-MEDIA-PASS "$log") == 1 ]]
    [[ $(grep -Fxc AVH-MATERIAL-FRAME-PASS "$log") == 3 ]]
    [[ $(grep -Fxc AVH-AA-PHONE-HOME-PASS "$log") == 2 ]]
    grep -Fxq AVH-AA-USB-MATERIAL-PASS "$log"
    grep -Fxq AVH-USB-MATERIAL-RETURN-PASS "$log"
    grep -Fxq AVH-WIRELESS-ANDROID-PASS "$log"
    grep -Fxq AVH-WIRELESS-CARPLAY-AUTH-PASS "$log"
    grep -Fxq AVH-CARPLAY-PIONEER-NO-CHIP-PASS "$log"
fi
if [[ ${1:-} == --wireless-lts || ${1:-} == --wireless-projection-lts ]]; then
    grep -Fxq AVH-LTS-WIRELESS-READY "$log"
    if [[ ${2:-} == --gerda ]]; then grep -Fxq AVH-GERDA-WIRELESS-READY "$log"; fi
    if grep -Eq 'AVH-LTS-WIRELESS-FAIL|Kernel panic|Internal error:|Unhandled fault:|BUG:|Oops:|WARNING: CPU:|Unknown symbol|invalid module format|failed to load regulatory.db' "$log"; then exit 1; fi
fi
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
