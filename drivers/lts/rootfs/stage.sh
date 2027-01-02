#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-2.0-only
# Turn an extracted 8.11 or linux-dap rootfs into a Linux 6 one, in a new
# directory. Only /init, /lib/modules and added wireless firmware change.
# funcmng, the updater and every other program stay byte for byte the same.
# MODULE-DIR is the lab guest's /lib from ../stage.sh.
set -euo pipefail
[[ $# == 3 ]] || { echo "Usage: $0 ROOTFS-DIR MODULE-DIR NEW-DIR" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
source=$(realpath "$1")
built=$(realpath "$2")
[[ ! -e $3 ]] || { echo "$3 already exists" >&2; exit 1; }
new=$(realpath -m "$3")
release=6.18.71-avh-lab
export LC_ALL=C
[[ -f $source/usr/bin/funcmng && -d $source/lib/modules/3.14.19 ]]
grep -q '^exec /sbin/init' "$source/init"
mkdir "$new"
cp -a "$source/." "$new/"
# 8.11 programs insert $(find /lib/modules/ -name FILE). A second kernel's
# tree would give them two matches, so only this one may remain.
rm -rf -- "$new/lib/modules/3.14.19"
dir=$new/lib/modules/$release
mkdir -p "$dir/extra"

declare -A have=()
add() {
    local name=$1 file=$built/$1.ko dest=extra dep
    [[ -z ${have[$name]:-} ]] || return 0
    have[$name]=1
    [[ -f $file ]] || { echo "Missing module $name" >&2; exit 1; }
    llvm-readelf -h "$file" | grep -E 'Machine: +ARM$' >/dev/null
    strings "$file" | grep "^vermagic=$release " >/dev/null || { echo "$name is for another kernel" >&2; exit 1; }
    # libaapsink has this path in its code. See the link below.
    [[ $name != ehci-hcd ]] || dest=kernel/drivers/usb/host
    mkdir -p "$dir/$dest"
    install -m644 "$file" "$dir/$dest/$name.ko"
    while read -r dep; do
        [[ -z $dep ]] || add "$(resolve "$dep")"
    done < <(strings "$file" | sed -n 's/^depends=//p' | tr , '\n')
}
# Module names use underscores where the file may have a hyphen.
resolve() {
    local file
    for file in "$built"/*.ko; do
        file=${file##*/}
        file=${file%.ko}
        if [[ ${file//-/_} == "${1//-/_}" ]]; then echo "$file"; return; fi
    done
    echo "$1"
}
while read -r name; do
    [[ -z $name || $name == \#* ]] || add "$name"
done < "$here/modules.list"
# The newer cfg80211 reads its rules from a signed file instead of CRDA.
install -m644 "$built/firmware/"regulatory.db{,.p7s} "$new/lib/firmware/"
if [[ ! -d $new/lib/firmware/aic8800D80 ]]; then
    cp -r "$built/firmware/aic8800D80" "$new/lib/firmware/"
fi
# avh-wifi-setup.sh and libaapsink use absolute 3.14.19 paths. find does not
# follow this link, so each file is still found once.
ln -s "$release" "$new/lib/modules/3.14.19"
touch "$dir"/modules.{order,builtin,builtin.modinfo}
depmod -b "$new" "$release"
# BusyBox 1.22 reads the text files only.
rm -f "$dir"/modules.*.bin "$dir"/modules.{order,builtin,builtin.modinfo}
[[ $(find "$new/lib/modules/" -name ehci-hcd.ko | wc -l) == 1 ]]
[[ -f $new/lib/modules/3.14.19/kernel/drivers/usb/host/ehci-hcd.ko ]]
install -m755 "$here/init" "$new/init"
# Nothing else may differ from the input.
diff -rq --no-dereference "$source" "$new" 2>/dev/null |
    grep -Ev "^(Only in .*/lib/modules: |Only in .*/lib/firmware: (regulatory|aic8800D80)|Files $source/init and |File .*/lib/modules/3\.14\.19 is a )" && exit 1
echo "AVH-LTS-ROOTFS modules=${#have[@]} bytes=$(cat "$dir"/extra/*.ko "$dir"/kernel/drivers/usb/host/*.ko | wc -c)"
