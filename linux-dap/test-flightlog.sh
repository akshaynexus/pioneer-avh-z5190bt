#!/bin/sh
# Host + ARMv7 verification for avh-flightlog:
#   - Refuses tmpfs /data and persists only once /data is ext4
#   - Rotates and preserves 3 previous boots (avh-boot.0..3.txt)
#   - Captures full ARM kernel Oops + stack traces & USB events from kmsg
#   - Mirrors non-frame diag records and synchronous --mark checkpoints
#   - Redacts/blocks PINs, MAC addresses, phone numbers, and serial numbers
#   - Flushes the flash cache after each marker and keeps room for markers
#   - Stops cleanly on /tmp/avh-bypass
set -eu
src=$(cd "$(dirname "$0")" && pwd)
stock=
if [ "$#" -eq 1 ]; then
    stock=$(cd "$1" && pwd)
fi
work=$(mktemp -d)
pid=
cleanup() {
    [ -n "$pid" ] && kill "$pid" 2>/dev/null || true
    rm -rf "$work"
}
trap cleanup EXIT
cd "$work"
mkdir -p data/log run tmp dev
: > dev/mtdblock2

compile() {
    if [ -z "$stock" ]; then
        "${CC:-cc}" -std=c11 -O2 -Wall -Wextra -Werror -fPIC -I"$src" "$@"
        return
    fi
    "${CC:-clang}" --target=armv7a-linux-gnueabihf -march=armv7-a -mfpu=vfpv3-d16 \
        -mfloat-abi=hard -mno-unaligned-access -std=c11 -O2 -Wall -Wextra -Werror -fPIC \
        -nostdlib -fuse-ld=lld -Wl,-T,"$src/avh_arm_glibc219.ld" -Wl,--hash-style=both \
        -Wl,-z,max-page-size=0x1000 -Wl,--dynamic-linker=/lib/ld-linux-armhf.so.3 \
        -I"$src" "$src/build/arm/avh_arm_crt.o" "$@" \
        "$stock/lib/libc.so.6" -Wl,--as-needed "$stock/lib/ld-linux-armhf.so.3"
}

compile \
    -DAVH_FLIGHT_BYPASS="\"$work/tmp/avh-bypass\"" \
    -DAVH_FLIGHT_MOUNTS="\"$work/mounts\"" \
    -DAVH_FLIGHT_DATA="\"/data\"" \
    -DAVH_FLIGHT_MTD="\"$work/dev/mtdblock\"" \
    -DAVH_FLIGHT_DIR="\"$work/data/log\"" \
    -DAVH_FLIGHT_KMSG="\"$work/kmsg\"" \
    -DAVH_FLIGHT_DIAG="\"$work/run/avh-diag.log\"" \
    -DAVH_FLIGHT_MARKS="\"$work/run/avh-flight-marks.log\"" \
    -DAVH_FLIGHT_LOCK="\"$work/run/avh-flightlog.lock\"" \
    -DAVH_FLIGHT_ROTATED="\"$work/run/avh-flightlog.rotated\"" \
    "$src/avh_flightlog.c" -o flightlog

run() {
    if [ -n "$stock" ]; then
        "${QEMU_ARM:-qemu-arm}" -cpu cortex-a9 -L "$stock" -E LD_LIBRARY_PATH=/lib:/usr/lib "$@"
    else
        "$@"
    fi
}

# 1. Refuses tmpfs /data: --mark writes only to /run, never /data/log
printf 'tmpfs /data tmpfs rw 0 0\n' > mounts
run ./flightlog --mark "usb_seen 1111:1111"
test -f run/avh-flight-marks.log
test ! -e data/log/avh-boot.0.txt

# 2. Switch /data to ext4 and verify 4 boots retain current + 3 previous boots
printf 'rootfs / rootfs rw 0 0\n%s/dev/mtdblock2 /data ext4 rw,noatime 0 0\n' "$work" > mounts
for b in 1 2 3 4; do
    rm -f run/avh-flightlog.rotated
    run ./flightlog --mark "boot_tag=$b"
done
grep -Fq "mark boot_tag=4" data/log/avh-boot.0.txt
grep -Fq "mark boot_tag=3" data/log/avh-boot.1.txt
grep -Fq "mark boot_tag=2" data/log/avh-boot.2.txt
grep -Fq "mark boot_tag=1" data/log/avh-boot.3.txt
test "$(stat -c %a data/log/avh-boot.0.txt)" = 600
if [ -n "$stock" ]; then
    # The marker must be written, synced and pushed out of mtdblock, in order.
    "${QEMU_ARM:-qemu-arm}" -cpu cortex-a9 -strace -L "$stock" \
        -E LD_LIBRARY_PATH=/lib:/usr/lib ./flightlog --mark --sync "insmod_start x" 2> trace
    awk '
        /avh-boot.0.txt.*O_APPEND/ { s = 1 }
        /write\(/ && s == 1 { s = 1.5 }
        /fsync\(/ && s == 1.5 { s = 2 }
        /dev\/mtdblock2/ && s == 2 { s = 3 }
        /ioctl\(/ && s == 3 { s = 4 }
        / sync\(/ && s == 4 { s = 5 }
        END { exit s != 5 }
    ' trace || { echo "FAIL: marker flush order" >&2; cat trace >&2; exit 1; }
    grep -Fq "mark insmod_start x" data/log/avh-boot.0.txt
fi

# A full log still takes the marker that explains a crash, and never grows
# past the cap.
cp data/log/avh-boot.0.txt saved
head -c 45000 /dev/zero | tr '\0' 'x' > data/log/avh-boot.0.txt
run ./flightlog --mark "insmod_start late"
grep -Fq "mark insmod_start late" data/log/avh-boot.0.txt
head -c 49140 /dev/zero | tr '\0' 'x' > data/log/avh-boot.0.txt
run ./flightlog --mark "over_the_cap"
test "$(stat -c %s data/log/avh-boot.0.txt)" = 49140
mv saved data/log/avh-boot.0.txt
run ./flightlog --mark "iSerialNumber=BC825D47CAAD"
run ./flightlog --mark "adapter BC825D47CAAD"

# 3. Daemon mode captures full ARM kernel Oops + stack trace + USB + diag, blocks secrets
rm -f run/avh-flightlog.rotated
rm -rf run/avh-flightlog.lock
cat > kmsg <<'EOF'
6,10,1000,-;usb 1-1: new high-speed USB device number 2 using ehci-platform
6,11,1100,-;usb 1-1: New USB device found, idVendor=1111, idProduct=1111
6,12,1200,-;usb 1-1: SerialNumber: SECRET_SERIAL_9999
1,13,2000,-;Unable to handle kernel NULL pointer dereference at virtual address 00000014
1,14,2001,-;Internal error: Oops: 5 [#1] SMP ARM
4,15,2002,-;Modules linked in: aic8800_fdrv(O) aic_load_fw(O)
4,16,2003,-;CPU: 0 PID: 412 Comm: insmod Tainted: G           O 3.14.19 #1
4,17,2004,-;PC is at aicwf_usb_probe+0x44/0x280 [aic8800_fdrv]
4,18,2005,-;LR is at usb_probe_interface+0x120/0x1f0
4,19,2006,-;pc : [<bf010044>]    lr : [<c0262a10>]    psr: 60000013
4,20,2007,-;sp : c6a21e00  ip : c6a21e30  fp : c6a21e2c
4,21,2008,-;r10: 00000000  r9 : c6a20000  r8 : c6910000
4,22,2009,-;Backtrace:
4,23,2010,-;[<bf010044>] (aicwf_usb_probe+0x44/0x280 [aic8800_fdrv]) from [<c0262a10>] (usb_probe_interface+0x120/0x1f0)
4,24,2011,-;[<c0262a10>] (usb_probe_interface+0x120/0x1f0) from [<c0224310>] (driver_probe_device+0x80/0x210)
4,25,2012,-;Code: e5943014 e3530000 0a000004 e5932000 (e5921014)
4,26,2013,-;---[ end trace 1234567890abcdef ]---
6,27,2020,-;Bluetooth 00:11:22:aa:bb:cc connected
6,28,2021,-;Incoming call +91 98765-43210
6,29,2022,-;Jan  1 00:00:12 buildroot [funcmng]: load module parameter : idVendor=0x8e4 idProduct=460 iManufacturer="Pioneer" iProduct="AV Receiver" iSerialNumber=BC825D47CAAD dev_addr=BC:82:5D:47:CA:AD
6,30,2023,-;Jan  1 00:00:12 buildroot [funcmng]: gadget iserialnumber=UNIT77 ready
6,31,2024,-;Jan  1 00:00:12 buildroot [funcmng]: gadget dev_addr=UNIT77
6,32,2025,-;Jan  1 00:00:12 buildroot [funcmng]: gadget BC825D47CAAD ready
6,33,2026,-;Jan  1 00:00:12 buildroot [funcmng]: media_detect_thread running.
6,34,2027,-;unrelated debug: loops done
0,35,2028,-;<0>kernel PANIC: fatal exception in interrupt
0,36,2029,-;bug: scheduling while atomic: insmod/412
0,37,2030,-;Oops for iSerialNumber=UNIT77
6,38,2031,-;usb 1-1: USB disconnect, device number 2
EOF
cat > run/avh-diag.log <<'EOF'
12 net state=6 configured=3 platform=0 error=0
13 event=frames a=10 b=60 value=123456 seq=1
13 event=frame_copy a=10 b=0 value=123456 seq=2
14 funcmng_usb action=hide_wifi vid=1111 pid=1111 bus=1
15 event=material_wait a=1 b=0 value=15728880 seq=2
15 event=material_off a=1 b=0 value=3000 seq=3
15 event=material_home a=6 b=1 value=22 seq=4
15 event=pin a=0 b=0 value=8642 seq=2
16 funcmng_crash sig=11
EOF

run ./flightlog --foreground &
pid=$!
i=0
while [ "$i" -lt 300 ]; do
    if [ -f data/log/avh-boot.0.txt ] && grep -Fq "funcmng_crash sig=11" data/log/avh-boot.0.txt; then
        break
    fi
    sleep 0.05
    i=$((i + 1))
done
touch tmp/avh-bypass
wait "$pid" || true
pid=

f=data/log/avh-boot.0.txt
grep -Fq "New USB device found, idVendor=1111, idProduct=1111" "$f"
grep -Fq "Unable to handle kernel NULL pointer dereference" "$f"
grep -Fq "Internal error: Oops: 5 [#1] SMP ARM" "$f"
grep -Fq "PC is at aicwf_usb_probe+0x44/0x280 [aic8800_fdrv]" "$f"
grep -Fq "[<bf010044>] (aicwf_usb_probe+0x44/0x280 [aic8800_fdrv])" "$f"
grep -Fq -- "---[ end trace 1234567890abcdef ]---" "$f"
grep -Fq "diag 12 net state=6 configured=3 platform=0 error=0" "$f"
grep -Fq "diag 14 funcmng_usb action=hide_wifi vid=1111 pid=1111 bus=1" "$f"
grep -Fq "diag 16 funcmng_crash sig=11" "$f"
grep -Fq "media_detect_thread running." "$f"
grep -Fq "kernel PANIC: fatal exception in interrupt" "$f"
grep -Fq "bug: scheduling while atomic" "$f"
grep -Fq "USB disconnect, device number 2" "$f"
grep -Fq "diag 15 event=material_wait a=1 b=0 value=15728880 seq=2" "$f"
grep -Fq "diag 15 event=material_home a=6 b=1 value=22 seq=4" "$f"
grep -Fq "diag 15 event=material_off a=1 b=0 value=3000 seq=3" "$f"
if grep -Eiq "serialnumber|dev_addr|BC825D47CAAD|BC:82|UNIT77|loops done" "$f" data/log/avh-boot.1.txt; then
    echo "FAIL: identifier leaked into flight log:" >&2
    cat "$f" >&2
    exit 1
fi
if grep -Eq "SECRET_SERIAL|00:11:22|98765|event=frames|event=frame_copy|event=pin|8642" "$f"; then
    echo "FAIL: disallowed data leaked into flight log:" >&2
    cat "$f" >&2
    exit 1
fi
# Previous boot 1 must now hold boot_tag=4 from step 2
grep -Fq "mark boot_tag=4" data/log/avh-boot.1.txt
grep -Fq "mark boot_tag=3" data/log/avh-boot.2.txt
grep -Fq "mark boot_tag=2" data/log/avh-boot.3.txt

echo "AVH-FLIGHTLOG-PASS${stock:+ (ARM)}"
