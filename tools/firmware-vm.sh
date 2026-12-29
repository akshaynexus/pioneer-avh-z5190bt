#!/usr/bin/env bash
# Host-only emulator. No device or disk passthrough.
set -euo pipefail
cd "$(dirname "$0")/.."
source tools/host-env.sh
mkdir -p out/stock
printf '%s  %s\n' f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269 firmware/CVJ2791-G.avh | sha256sum -c -
pkg-config --exists unicorn sdl2
cc -std=c11 -O2 -Wall -Wextra -Werror $(pkg-config --cflags unicorn sdl2) \
    tools/firmware-vm.c $(pkg-config --libs unicorn sdl2) -o out/stock/firmware-vm
exec out/stock/firmware-vm "$@"
