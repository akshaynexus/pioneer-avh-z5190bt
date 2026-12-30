#!/usr/bin/env bash
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
cd "$repo"
avh=$repo/firmware/CVJ2791-G.avh
echo "f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269  $avh" | sha256sum -c -
export PATH="$repo/tools/bin:$repo/tools/qemu:$PATH"
export LC_ALL=C
export JOBS=${JOBS:-$(nproc)}
[[ $JOBS =~ ^[1-9][0-9]*$ ]]
for tool in clang ld.lld llvm-ar llvm-nm llvm-objcopy llvm-strip llvm-readelf make \
    git rustc flex bison bc cpio xz unsquashfs qemu-system-arm; do
    command -v "$tool" >/dev/null || { echo "Missing $tool" >&2; exit 1; }
done
base=${TMPDIR:-/tmp}
[[ $base == /* && $base != *[[:space:]]* ]] || { echo 'Kbuild needs a space-free absolute TMPDIR' >&2; exit 1; }
work=$(mktemp -d "$base/avh-lts.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
kernel=$work/linux-6.18.71
out=$work/artifacts
guest=$work/guest
stock=$work/stock
mkdir -p drivers/sources out "$out" "$guest"/{bin,dev,proc,sys,lib/firmware,tmp,run}
(
    cd drivers/sources
    bash ../fetch-archive.sh https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-6.18.71.tar.xz
    bash ../fetch-archive.sh https://cdn.kernel.org/pub/software/network/wireless-regdb/wireless-regdb-2026.09.03.tar.xz
    sha256sum -c "$here/SHA256SUMS"
    tar xf linux-6.18.71.tar.xz -C "$work"
    tar xf wireless-regdb-2026.09.03.tar.xz -C "$work"
)
echo "Building 6.18.71, ARM Cortex-A9, $JOBS jobs"
"$here/kernel.sh" "$kernel"
"$here/stage.sh" "$work" "$avh"
"$here/run.sh" "$out"
"$here/board/check.sh" "$kernel" "$avh" "$out/board"
(
    cd "$out"
    find . -type f ! -name SHA256SUMS -print0 | sort -z | xargs -0 sha256sum >SHA256SUMS
)
# Publish only a complete, tested set. Never mix an old kernel with new modules.
dest=$(mktemp -d "$repo/out/lts.XXXXXXXX")
cp -a "$out/." "$dest/"
(cd "$dest" && sha256sum -c --quiet SHA256SUMS)
ln -s "${dest##*/}" "$dest.link"
mv -Tf "$dest.link" "$repo/out/lts"
echo "ARM lab verified: $dest (out/lts). No AVH or flash media generated."
