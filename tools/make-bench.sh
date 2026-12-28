#!/usr/bin/env bash
# Make the standalone ARM installer and separate virtual-machine initramfs.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p out/vm
compiler=(rustc "--remap-path-prefix=$(rustc --print sysroot)=/rust" --edition=2021 --target armv7-unknown-linux-musleabihf -Clinker=rust-lld -Cpanic=abort -Copt-level=s -Cstrip=symbols)
"${compiler[@]}" tools/install-arm.rs -o out/avh-bench-armv7
work=$(mktemp -d /tmp/avh-init.XXXXXXXX)
trap 'rm -rf -- "$work"' EXIT
mkdir "$work"/{dev,root,proc}
"${compiler[@]}" tools/candidate-init.rs -o "$work/init"
(
    cd "$work"
    touch --date=@1542223442 dev root proc init
    printf '%s\n' dev root proc init | cpio --reproducible --quiet -o -H newc --owner=0:0 | gzip -n -5
) > out/vm/bench-init.cpio.gz
