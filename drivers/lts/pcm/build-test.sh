#!/usr/bin/env bash
# Build an ARM-only guest test, with no host sound access.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$1/bin"
stock=$2/lib/modules/3.14.19/extra/gerda_pcm.ko
avh=$here/../../../firmware/CVJ2791-G.avh
lib=$here/../../../tools/lib
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
echo "764518d498b4f369257902c190a0543bec8d128f1ab5e90d5654cc82327dd0f8  $stock" | sha256sum -c -
echo "f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269  $avh" | sha256sum -c --quiet -
llvm-objcopy --dump-section ".text=$tmp/text" --dump-section ".data=$tmp/data" "$stock" "$tmp/local.o"
rustc --edition=2021 -L "$lib" -Dwarnings "$here/stock.rs" -o "$tmp/reference"
LD_LIBRARY_PATH="$lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" "$tmp/reference" "$tmp/text" "$tmp/data" "$1/pcm.ref"
rustc --edition=2021 -L "$lib" -Dwarnings "$here/ownership_check.rs" -o "$tmp/ownership"
LD_LIBRARY_PATH="$lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" "$tmp/ownership" "$avh" "$tmp/text" "$tmp/data"
rustc --edition=2021 --target armv7-unknown-linux-musleabihf -Clinker=rust-lld \
    -Cpanic=abort -Copt-level=s -Cstrip=symbols -Dwarnings \
    "$here/pcm-test.rs" -o "$1/bin/pcm-test"
