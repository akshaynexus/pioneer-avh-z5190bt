#!/usr/bin/env bash
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
cd "$repo"
for init in guest-init wireless-init.sh board/check-guest.sh rootfs/init rootfs/guest-test.sh; do sh -n "$here/$init"; done
avh=$repo/firmware/CVJ2791-G.avh
echo "f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269  $avh" | sha256sum -c -
export PATH="$repo/tools/bin:$repo/tools/qemu:$PATH"
export LC_ALL=C
export JOBS=${JOBS:-$(nproc)}
[[ $JOBS =~ ^[1-9][0-9]*$ ]]
for tool in clang ld.lld llvm-ar llvm-nm llvm-objcopy llvm-strip llvm-readelf make \
    git cargo rustc flex bison bc cpio xz unsquashfs qemu-system-arm qemu-arm readelf python3 ffmpeg protoc; do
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
# Stage a fresh locked decoder before the long kernel build. The test-only
# binary lives in the guest filesystem, outside the kernel image.
step() { echo "AVH-STEP $1/6 $2"; }
audio_target=armv7-unknown-linux-musleabihf
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER=${CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER:-rust-lld}
if [[ ${AVH_STRICT_OFFLINE:-0} == 1 ]]; then export CARGO_NET_OFFLINE=true; fi
step 1 "Building the test decoder"
cargo build --locked --release -j "$JOBS" -p avh-audio --features airplay --target "$audio_target"
"$here/audio.sh" "$guest" "${CARGO_TARGET_DIR:-target}/$audio_target/release/avh-audio"
step 2 "Unpacking pinned sources"
(
    cd drivers/sources
    bash ../fetch-archive.sh https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-6.18.71.tar.xz
    bash ../fetch-archive.sh https://cdn.kernel.org/pub/software/network/wireless-regdb/wireless-regdb-2026.09.03.tar.xz
    sha256sum -c "$here/SHA256SUMS"
    tar xf linux-6.18.71.tar.xz -C "$work"
    tar xf wireless-regdb-2026.09.03.tar.xz -C "$work"
)
echo "Building 6.18.71, ARM Cortex-A9, $JOBS jobs"
step 3 "Building the kernel"
"$here/kernel.sh" "$kernel"
step 4 "Building drivers and the guest"
"$here/stage.sh" "$work" "$avh"
step 5 "Booting both guests and checking the board model"
# Separate emulators with separate logs. The Gerda boot needs the board check's
# device tree, so those two stay in order.
gerda_checks() {
    "$here/board/check.sh" "$kernel" "$avh" "$out/board"
    bash "$here/board/check-reservations.sh" "$kernel" "$out" "$guest"
    "$here/run.sh" "$out" --gerda
    # A complete 8.11 root on this kernel, then the image with the whole
    # board description. Neither is published or put in a package.
    unsquashfs -no-progress -processors 2 -o $((0x225f400)) -d "$work/rootfs" "$avh" >/dev/null 2>&1 ||
        [[ -x $work/rootfs/usr/bin/funcmng ]]
    "$here/rootfs/stage.sh" "$work/rootfs" "$guest/lib" "$work/rootfs-6"
    "$here/rootfs/test.sh" "$work/rootfs-6" "$kernel" "$out/board" "$out/board"
    "$here/board/full-boot.sh" "$kernel" "$out/board" "$work/full"
}
. "$here/jobs.sh"
avh_logs=$work/check-logs
mkdir "$avh_logs"
trap 'avh_stop; exit 130' INT TERM HUP
avh_start boot "$here/run.sh" "$out"
avh_start gerda gerda_checks
avh_start aic env LD_LIBRARY_PATH="$repo/tools/qemu/lib" \
    "$here/../aic8800/vexpress.sh" "$guest" "$guest" "$out"
avh_join
cp "$avh_logs/aic.log" "$out/aic.log"
trap - INT TERM HUP
python3 "$here/port-report.py" "$out"
step 6 "Publishing the verified set"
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
