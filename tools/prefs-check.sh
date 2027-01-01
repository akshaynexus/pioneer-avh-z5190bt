#!/usr/bin/env bash
# Run the controller's real callback and polling code in an isolated ARM process.
set -euo pipefail
cd "$(dirname "$0")/.."
work=$(mktemp -d "${TMPDIR:-/tmp}/avh-prefs.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
clang --target=armv7-linux-gnueabihf -mcpu=cortex-a9 -marm -mno-unaligned-access \
    -std=c11 -O2 -ffreestanding -nostdlib -static -fno-stack-protector \
    -fuse-ld=lld -Wl,-e,_start,-z,noexecstack -Wall -Wextra -Werror -Wno-unused-function \
    tools/prefs-check.c -o "$work/check"
timeout 10 qemu-arm -cpu cortex-a9 "$work/check"
