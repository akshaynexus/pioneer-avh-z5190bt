#!/usr/bin/env bash
# Rebuild in a private source tree. Linux Kbuild cannot handle spaces in M=.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
. "$here/../parallel.sh"
kernel=$1
bash "$here/board/integrate.sh" "$kernel"
cd "$kernel"
export ARCH=arm LLVM=1 KBUILD_BUILD_USER=avh KBUILD_BUILD_HOST=lts
export KBUILD_BUILD_TIMESTAMP="2026-12-23 00:00:00 +0000" KBUILD_BUILD_VERSION=1
avh_make -s vexpress_defconfig
cp "$here/avh.config" avh.config
scripts/kconfig/merge_config.sh -Q -m .config avh.config
avh_make -s olddefconfig
while IFS= read -r item; do
    case $item in
        CONFIG_*|'# CONFIG_'*) grep -qxF "$item" .config || { echo "Missing $item" >&2; exit 1; } ;;
    esac
done < "$here/avh.config"
avh_make -s zImage arm/vexpress-v2p-ca9.dtb modules headers
