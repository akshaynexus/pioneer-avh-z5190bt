#!/usr/bin/env bash
# Start the emulated receiver: the Material window, its Linux side, the real
# Wi-Fi adapter and this computer's Bluetooth. Needs no root once the
# adapter's udev rule is installed (see README.md). Logs go to logs/latest.
set -euo pipefail
cd "$(dirname "$0")"
log=logs/$(date +%Y%m%d-%H%M%S); mkdir -p "$log"; ln -sfn "${log#logs/}" logs/latest
status=$PWD/$log/wireless.status
pids=()
finish() {
    if [[ -s $log/qemu.pid ]]; then kill "$(< "$log/qemu.pid")" 2>/dev/null || :; fi
    kill "${pids[@]}" 2>/dev/null || :
    rm -f "$log/screen.shm" "$log/init.gz"
    wait 2>/dev/null || :
}
trap finish EXIT
if [[ -z ${NO_ADAPTER:-} ]]; then ./bridge 3241 > "$log/adapter.log" & pids+=($!); fi
if [[ -z ${NO_BLUETOOTH:-} ]]; then python3 bluetooth.py 3242 3243 > "$log/bluetooth.log" 2>&1 & pids+=($!); fi
./screen 3244 "$PWD/$log/screen.shm" > "$log/screen.log" 2>&1 & pids+=($!)
car=$(timeout 3 bluetoothctl show 2>/dev/null | sed -n '1s/^Controller \([0-9A-F:]*\).*/\1/p' || :)
# LINUX=6 starts the newer kernel under the same firmware files.
kernel=zImage dtb=vexpress-v2p-ca9.dtb initrd=init.gz memory=1024
if [[ ${LINUX:-3} == 6 ]]; then
    kernel=linux6/zImage dtb=linux6/vexpress-v2p-ca9.dtb initrd=$log/init.gz memory=760 # this kernel has no highmem
    cat init.gz linux6/modules.gz > "$initrd"
fi
# The board's own network card carries under 1 MB/s here. Use the fast one.
net=(-netdev user,id=net -device virtio-net-device,netdev=net)
linux() {
    qemu-system-arm -M vexpress-a9 -smp 2 -m "${MEMORY:-$memory}" -display none -serial stdio -monitor none \
        -audio none -no-reboot -pidfile "$log/qemu.pid" "${net[@]}" -kernel "$kernel" -dtb "$dtb" -initrd "$initrd" \
        -append "console=ttyAMA0 rdinit=/init panic=1 ${DEBUG:+slub_debug=FZPU} printk.time=1 ignore_loglevel ${car:+AVH_BT_ADDR=$car} AVH_AAP_LOG=${AAP_LOG:-7} ${EXTRA:-}" \
        < /dev/null 2>&1 | stdbuf -o0 tr -d '\r\000' | tee "$log/receiver.log" |
    while IFS= read -r line; do
        # The window shows the receiver's own wireless status.
        if [[ $line == 'STATUS {'* ]]; then
            sed -E 's/"owner_pid":[0-9]+,//' <<< "${line#STATUS }" > "$status.new" && mv "$status.new" "$status"
        fi
        printf '%s\n' "$line"
    done
}
if [[ -n ${NO_WINDOW:-} ]]; then linux; exit; fi
linux > "$log/all.log" & pids+=($!)
for _ in {1..50}; do grep -q '^screen ready' "$log/screen.log" && break; sleep 0.1; done
read -r state refresh < controller.args
echo "Starting. The Material window opens in a few seconds. Logs: $PWD/$log"
AVH_VM_BLUETOOTH=3243 AVH_VM_SCREEN=$PWD/$log/screen.shm AVH_WIRELESS_STATUS=$status LD_LIBRARY_PATH=$PWD \
    ./controller --candidate controller.avh "$state" --layer "$refresh" ${WINDOW_ARGS:-} > "$log/window.log" 2>&1 ||
    { tail -n 20 "$log/window.log"; echo 'The Material window stopped.'; }
