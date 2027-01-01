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
# Limit per-CPU free lists before the initramfs is unpacked. A late sysctl
# leaves early boot pages on the local lists until the next drain.
if ! grep -Fxq 'static int percpu_pagelist_high_fraction = 384;' mm/page_alloc.c; then
    patch -s --fuzz=0 -p1 --no-backup-if-mismatch < "$here/percpu-pages.patch"
fi
# Keep single-reader Unix packet handoffs local when CPU affinity allows.
# Check the entire patch on reused private trees before skipping it.
if ! patch -s -f -R --dry-run --fuzz=0 -p1 < "$here/unix-seqpacket.patch" >/dev/null; then
    patch -s --forward --fuzz=0 -p1 --no-backup-if-mismatch < "$here/unix-seqpacket.patch"
fi
# Keep -Os for most of the image. The per-object flags follow the global
# option in Kbuild and cover process launch, page faults, the XZ root and
# the socket path used by the compositor. Do not change the ARM ABI, PAN,
# stack protector or scheduler policy. This is the private extracted tree.
avh_tune_cortex_a9() {
    local dir=$1 object flag
    shift
    for object in "$@"; do
        [[ -f $dir/$object.c && -f $dir/Makefile ]]
        flag="CFLAGS_$object.o += -O2 -mtune=cortex-a9"
        grep -Fxq "$flag" "$dir/Makefile" || printf '\n%s\n' "$flag" >>"$dir/Makefile"
    done
}
avh_tune_cortex_a9 net/unix af_unix
avh_tune_cortex_a9 net/core sock skbuff datagram
avh_tune_cortex_a9 net socket
avh_tune_cortex_a9 kernel/sched core fair
avh_tune_cortex_a9 kernel fork exit
avh_tune_cortex_a9 fs exec read_write open namei file filesystems binfmt_elf
avh_tune_cortex_a9 mm memory slub filemap mmap
avh_tune_cortex_a9 lib/xz xz_dec_lzma2 xz_dec_stream
avh_tune_cortex_a9 arch/arm/mm fault flush
avh_tune_cortex_a9 fs/squashfs file cache block
avh_make -s vexpress_defconfig
cp "$here/avh.config" avh.config
scripts/kconfig/merge_config.sh -Q -m .config avh.config
avh_make -s olddefconfig
while IFS= read -r item; do
    case $item in
        CONFIG_*|'# CONFIG_'*) grep -qxF "$item" .config || { echo "Missing $item" >&2; exit 1; } ;;
    esac
done < "$here/avh.config"
avh_make -s zImage arm/vexpress-v2p-ca9.dtb arm/avh-vexpress-v2p-ca9.dtb modules headers
