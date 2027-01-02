#!/usr/bin/env bash
# Apply only to an extracted, disposable upstream 6.18.71 source tree.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tree=$(cd "${1:?supply the extracted 6.18.71 kernel source path}" && pwd)
[[ ! -e $tree/.git && -f $tree/arch/arm/Makefile && -f $tree/drivers/Makefile ]]
for field in 'VERSION = 6' 'PATCHLEVEL = 18' 'SUBLEVEL = 71'; do
    grep -Fxq "$field" "$tree/Makefile"
done
target=$tree/drivers/avh-gerda
mkdir -p "$target"
for name in Kbuild Kconfig gerda-serial-vm.h gerda-l2.h gerda-{machine,uart,timer,nor,sioext,l2,gpio,smsc911x,controls}.c; do
    cmp -s "$here/$name" "$target/$name" || install -m 644 "$here/$name" "$target/$name"
done
for name in panasonic_seq.h panasonic_shared.h panasonic_host.h; do
    cmp -s "$here/../usb/$name" "$target/$name" || install -m 644 "$here/../usb/$name" "$target/$name"
done
controls=$tree/include/linux/gerda-controls.h
cmp -s "$here/gerda-controls.h" "$controls" || install -m 644 "$here/gerda-controls.h" "$controls"
# Keep the upstream CoreTile description intact for non-emulated targets.
dts=avh-vexpress-v2p-ca9.dts
dest=$tree/arch/arm/boot/dts/arm/$dts
cmp -s "$here/$dts" "$dest" || install -m 644 "$here/$dts" "$dest"
entry='obj-$(CONFIG_ARM) += avh-gerda/'
grep -Fxq "$entry" "$tree/drivers/Makefile" || printf '\n%s\n' "$entry" >> "$tree/drivers/Makefile"
entry='source "drivers/avh-gerda/Kconfig"'
grep -Fxq "$entry" "$tree/drivers/Kconfig" || printf '\n%s\n' "$entry" >> "$tree/drivers/Kconfig"
# Panasonic's Ethernet bridge operations, added to the upstream SMSC driver.
smsc=$tree/drivers/net/ethernet/smsc
cmp -s "$here/smsc911x-gerda.h" "$smsc/smsc911x-gerda.h" ||
    install -m 644 "$here/smsc911x-gerda.h" "$smsc/smsc911x-gerda.h"
grep -Fxq '#include "smsc911x-gerda.h"' "$smsc/smsc911x.c" ||
    patch -s -d "$tree" -p1 --no-backup-if-mismatch < "$here/smsc911x-gerda.patch"
grep -Fq 'bool gerda_vm_bus;' "$smsc/smsc911x.c" ||
    patch -s --fuzz=0 -d "$tree" -p1 --no-backup-if-mismatch < "$here/smsc911x-vm.patch"
# Only the MN adapter implements the three 8.11 private i2c-dev requests.
if ! grep -Fq '(*mn_control)' "$tree/include/linux/i2c.h"; then
    patch -s --fuzz=0 -d "$tree" -p1 --no-backup-if-mismatch < "$here/../i2c/mn-control.patch"
fi
grep -Fq 'return client->adapter->algo->mn_control(' "$tree/drivers/i2c/i2c-dev.c"
# The stock header gates only 8250 console output and non-root USB hubs.
policy=$tree/include/linux/gerda-policy.h
cmp -s "$here/gerda-policy.h" "$policy" || install -m 644 "$here/gerda-policy.h" "$policy"
if ! grep -Fq 'gerda_console_allowed()' "$tree/drivers/tty/serial/8250/8250_core.c"; then
    patch -s --fuzz=0 -d "$tree" -p1 --no-backup-if-mismatch < "$here/gerda-policy.patch"
fi
grep -Fq 'gerda_external_hub_allowed()' "$tree/drivers/usb/core/hub.c"
# Panasonic's EHCI glue stays inside ehci-hcd.ko because funcmng inserts and
# removes that name. The root hub files and short-circuit policy are usbcore's.
usb=$tree/drivers/usb
cmp -s "$here/../usb/ehci-panasonic.c" "$usb/host/ehci-panasonic.c" ||
    install -m 644 "$here/../usb/ehci-panasonic.c" "$usb/host/ehci-panasonic.c"
cmp -s "$here/../usb/hub-gerda.h" "$usb/core/hub-gerda.h" ||
    install -m 644 "$here/../usb/hub-gerda.h" "$usb/core/hub-gerda.h"
if ! grep -Fq '#include "ehci-panasonic.c"' "$usb/host/ehci-hcd.c"; then
    patch -s --fuzz=0 -d "$tree" -p1 --no-backup-if-mismatch < "$here/../usb/gerda-host.patch"
fi
# The NCM network device moves off its UDC on unbind. A reference to
# the old net/ class directory otherwise pins the gadget after close.
if ! grep -Fq 'cleanup_glue_dir(dev, old_glue_dir)' "$tree/drivers/base/core.c"; then
    patch -s --fuzz=0 -d "$tree" -p1 --no-backup-if-mismatch < "$here/../usb/udc-release.patch"
fi
