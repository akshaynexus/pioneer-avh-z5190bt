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
for name in Kbuild Kconfig gerda-{machine,uart,timer,nor,sioext,l2,gpio,smsc911x}.c; do
    cmp -s "$here/$name" "$target/$name" || install -m 644 "$here/$name" "$target/$name"
done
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
