#!/bin/sh
# Run the export with a simulated receiver and a temporary USB directory.
set -eu
src=$1
stock=$2
root=$PWD/root
usb=$PWD/usb
mkdir -p "$root/usr/lib/avh" "$root/run" "$root/tmp" "$root/var/log" "$root/data/log" "$usb"
cat > "$root/usr/lib/avh/avh-dap-ctl" <<'DATA'
#!/bin/sh
echo '  bluetooth(hw:0,3) active=1 rate=44100 ch=2 fmt=S16_LE(2) bits=16 eligible=1 dsp=1 pid=630'
echo 'not a valid status line, never-copy-this'
DATA
chmod +x "$root/usr/lib/avh/avh-dap-ctl"
cat > secrets <<'DATA'
PIN 8642
raw 30 30 31 31 32 32 33 33
Bluetooth 00:11:22:aa:bb:cc
secret=never-copy-this
Incoming call +91 98765-43210
DATA
for path in run/avh-wireless.status run/avh-wireless.log run/avh-wifi.log run/avh-diag.log \
        var/log/kern.log var/log/user.log var/log/intercpu.log data/log/dump; do
    cp secrets "$root/$path"
done
echo 'WLAN interface never-copy-this present' >> "$root/run/avh-wifi.log"
echo '42 net state=3 configured=3 platform=1 error=0' >> "$root/run/avh-diag.log"
echo '43 event=light a=10 b=15 value=90 seq=3' >> "$root/run/avh-diag.log"
echo '44 state front=22 ext=0 bt_connected=1 bt_play_state=3 bt_audio_enabled=1 bt_slot=5 volume=20 mute=1 dimmer=2 backlight=60 brightness_request=48 wheel=2' >> "$root/run/avh-diag.log"
echo '45 event=pin a=0 b=0 value=8642 seq=4' >> "$root/run/avh-diag.log"
echo '46 event=key a=5 b=0 value=14 seq=5' >> "$root/run/avh-diag.log"
echo '46 event=material_wait a=1 b=0 value=15728880 seq=6' >> "$root/run/avh-diag.log"
echo '46 event=material_home a=6 b=1 value=22 seq=7' >> "$root/run/avh-diag.log"
echo '46 event=frame_copy a=40 b=1 value=2366963792 seq=8' >> "$root/run/avh-diag.log"
echo '47 funcmng_usb action=hide_wifi vid=1111 pid=1111 bus=1' >> "$root/run/avh-diag.log"
cat > "$root/data/log/avh-boot.0.txt" <<'DATA'
AVH flight log v1
5 mark usb_seen 1111:1111
6 mark insmod_start aic_load_fw
7 kmsg PC is at aicwf_usb_probe+0x44/0x280 [aic8800_fdrv]
8 kmsg [<bf010044>] (aicwf_usb_probe+0x44/0x280 [aic8800_fdrv]) from [<c0262a10>] (usb_probe_interface+0x120/0x1f0)
9 kmsg PIN 8642 never-copy-this
10 kmsg Bluetooth 00:11:22:aa:bb:cc
11 kmsg Jan  1 00:00:12 buildroot [funcmng]: load module parameter : idVendor=0x8e4 idProduct=460 iManufacturer="Pioneer" iProduct="AV Receiver" iSerialNumber=BC825D47CAAD dev_addr=BC
12 kmsg Jan  1 00:00:12 buildroot [funcmng]: gadget iSerialNumber=UNIT77
13 kmsg Jan  1 00:00:12 buildroot [funcmng]: gadget dev_addr=UNIT77
14 kmsg Jan  1 00:00:12 buildroot [funcmng]: gadget BC825D47CAAD ready
15 kmsg Jan  1 00:00:12 buildroot [funcmng]: media_detect_thread running.
16 kmsg <0>kernel PANIC: fatal exception in interrupt
diag 17 event=material_off a=1 b=0 value=3000 seq=6
DATA
printf 'AVH flight log v1\n2 mark prev_boot_1\n' > "$root/data/log/avh-boot.1.txt"
printf 'AVH flight log v1\n2 mark prev_boot_2\n' > "$root/data/log/avh-boot.2.txt"
printf 'AVH flight log v1\n2 mark prev_boot_3\n' > "$root/data/log/avh-boot.3.txt"
cat >> "$root/run/avh-wifi.log" <<'DATA'
Mode switch failed (7).
Failed to insert aic8800_fdrv. Check dmesg and replug to retry.
Unrecognized USB 368b:8d88
Unrecognized USB never-copy-this
No WLAN interface from a69c:8d81
DATA
cp secrets "$root/run/kmsg"
cat >> "$root/run/kmsg" <<'DATA'
[   12.000000] aic8800_fdrv: Unknown symbol wiphy_new (err 0) never-copy-this
[   13.000000] PC is at rwnx_init+0x10/0x200 [aic8800_fdrv] never-copy-this
DATA
# Redirect only this test copy, keeping the production paths constant.
sed -e 's|^PATH=.*|PATH=/usr/bin:/bin|' -e 's|^sync$|:|' \
    -e "s|/bin/dmesg|cat $root/run/kmsg|" \
    -e "s| /tmp/| $root/tmp/|g; s| /run/| $root/run/|g; s| /var/| $root/var/|g; s| /usr/lib/avh/| $root/usr/lib/avh/|g; s| /data/| $root/data/|g; s|\"/data/|\"$root/data/|g" \
    "$src/avh-export.sh" > export.sh
run_export() {
    if [ -n "$stock" ]; then
        "${QEMU_ARM:-qemu-arm}" -cpu cortex-a9 -L "$stock" "$stock/bin/busybox" sh export.sh "$usb"
    else
        sh export.sh "$usb"
    fi
}
run_export
file=$usb/avh-diag.txt
grep -Fxq 'WLAN interface present' "$file"
grep -Fq 'net state=3 configured=3 platform=1 error=0' "$file"
grep -Fq 'event=light a=10 b=15 value=90 seq=3' "$file"
grep -Fq 'bt_slot=5 volume=20 mute=1' "$file"
grep -Fxq 'bluetooth(hw:0,3) active=1 rate=44100 ch=2 fmt=S16_LE(2) bits=16 eligible=1 dsp=1' "$file"
grep -Fxq 'AVH diagnostics complete.' "$file"
grep -Fxq 'USB switch failed (7)' "$file"
grep -Fxq 'Module insertion failed aic8800_fdrv' "$file"
grep -Fxq 'Unrecognized USB 368b:8d88' "$file"
grep -Fxq 'No WLAN interface from a69c:8d81' "$file"
grep -Fxq 'aic8800_fdrv: Unknown symbol wiphy_new' "$file"
grep -Fxq 'PC is at rwnx_init+0x10/0x200 [aic8800_fdrv]' "$file"
grep -Fq 'event=key a=5 b=0 value=14 seq=5' "$file"
grep -Fq 'funcmng_usb action=hide_wifi vid=1111 pid=1111 bus=1' "$file"
grep -Fq '5 mark usb_seen 1111:1111' "$file"
grep -Fq '7 kmsg PC is at aicwf_usb_probe+0x44/0x280 [aic8800_fdrv]' "$file"
grep -Fq '2 mark prev_boot_1' "$file"
grep -Fq '2 mark prev_boot_2' "$file"
grep -Fq '2 mark prev_boot_3' "$file"
grep -Fxq '46 event=material_wait a=1 b=0 value=15728880 seq=6' "$file"
grep -Fxq '46 event=material_home a=6 b=1 value=22 seq=7' "$file"
grep -Fxq '46 event=frame_copy a=40 b=1 value=2366963792 seq=8' "$file"
grep -Fxq 'diag 17 event=material_off a=1 b=0 value=3000 seq=6' "$file"
grep -Fq 'media_detect_thread running.' "$file"
grep -Fq 'kernel PANIC: fatal exception in interrupt' "$file"
if grep -Eiq 'serialnumber|dev_addr|BC825D47CAAD|UNIT77' "$file"; then exit 1; fi
if grep -Eq '8642|30 30 31|00:11:22|never-copy-this|98765' "$file"; then exit 1; fi
[ "$(ls -A "$usb" | wc -l)" -eq 1 ]
cmp secrets "$root/var/log/kern.log"
cmp secrets "$root/data/log/dump"
mv "$file" previous
ln -s "$PWD/secrets" "$file"
if run_export; then exit 1; fi
rm "$file"
touch "$root/tmp/avh-bypass"
if run_export; then exit 1; fi
[ -z "$(ls -A "$usb")" ]
echo AVH-PRIVATE-EXPORT-PASS
