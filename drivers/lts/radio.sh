#!/usr/bin/env bash
# Build only the loader and USB interface for this project's AIC8800D80 adapter.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
. "$here/../parallel.sh"
kernel=$1
work=$2
root=$3
driver=$work/aic/drivers/aic8800
aic=$here/../aic8800
rev=0653fa1324d42681bc3cfdc5aaf649c01f229f53
source_repo=${AIC_SOURCE:-https://github.com/shenmintao/aic8800d80.git}
if [[ ${AVH_STRICT_OFFLINE:-0} == 1 ]]; then
    [[ -d $source_repo ]] || { echo 'Set AIC_SOURCE to a local checkout for offline builds.' >&2; exit 1; }
fi
git init -q "$work/aic"
git -C "$work/aic" fetch -q --depth=1 "$source_repo" "$rev"
git -C "$work/aic" checkout -q --detach "$rev"
git -C "$work/aic" apply "$here/usb-only.patch" "$here/aic-clang.patch"
sed 's|.*|MODULE_FIRMWARE("aic8800D80/&");|' "$aic/firmware.list" > "$driver/aicwf_firmware.h"
while read -r file; do
    install -Dm644 "$work/aic/fw/aic8800D80/$file" "$root/lib/firmware/aic8800D80/$file"
done < "$aic/firmware.list"
avh_make -s -C "$kernel" ARCH=arm LLVM=1 M="$driver" KDIR="$kernel" \
    CONFIG_PLATFORM_UBUNTU=y CONFIG_USE_5G=y CONFIG_DEBUG_FS=n CONFIG_AIC_ZLP_QUIRK=n \
    CONFIG_USE_WIRELESS_EXT=n CONFIG_USE_FW_REQUEST=y CONFIG_PREALLOC_RX_SKB=n \
    CONFIG_PREALLOC_TXQ=n CONFIG_TXRX_THREAD_PRIO=n CONFIG_FILTER_TCP_ACK=n \
    CONFIG_USB_ALIGN_DATA=n KCFLAGS=-mno-unaligned-access modules
for name in aic_load_fw aic8800_fdrv; do
    install -m644 "$driver/$name/$name.ko" "$root/lib/"
    id=8D80
    if [[ $name == aic8800_fdrv ]]; then id=8D81; fi
    [[ $(strings "$root/lib/$name.ko" | grep '^alias=usb:') == "alias=usb:vA69Cp${id}d*dc*dsc*dp*icFFiscFFipFFin*" ]]
done
mkdir -p "$root/usr/sbin"
clang --target=armv7-linux-gnueabihf -march=armv7-a -mno-unaligned-access -Os \
    -fuse-ld=lld -Wall -Wextra -Werror -nostdlib -fno-stack-protector \
    -isystem "$kernel/usr/include" -Wl,--dynamic-linker=/lib/ld-linux-armhf.so.3 \
    -Wl,-z,noexecstack "$aic/aic-modeswitch.c" "$root/lib/libc.so.6" -o "$root/usr/sbin/aic-modeswitch"
# Change only the guest's module directory. No edits to stock startup.
sed 's|^modules=/lib/modules/3.14.19/extra$|modules=/lib|' "$aic/avh-wifi-setup.sh" > "$root/usr/sbin/avh-wifi-setup.sh"
grep -qx 'modules=/lib' "$root/usr/sbin/avh-wifi-setup.sh"
chmod 755 "$root/usr/sbin/avh-wifi-setup.sh"
# Use exactly the USB transaction fixtures and watcher checks from 3.14.
# Only the test process loads this mock. It stays out of the guest archive.
clang --target=armv7-linux-gnueabihf -march=armv7-a -mno-unaligned-access -Os \
    -fuse-ld=lld -Wall -Wextra -Werror -nostdlib -fno-stack-protector \
    -isystem "$kernel/usr/include" -fPIC -shared -Wl,-z,noexecstack \
    "$aic/mock-usb.c" "$root/lib/libc.so.6" -o "$work/mock-usb.so"
python3 "$aic/test-runtime.py" "$root" "$root" "$work/mock-usb.so"
