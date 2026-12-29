#!/usr/bin/env bash
# Host-only emulator. No device or disk passthrough.
set -euo pipefail
cd "$(dirname "$0")/.."
source tools/host-env.sh
mkdir -p out/stock
printf '%s  %s\n' f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269 firmware/CVJ2791-G.avh | sha256sum -c -
pkg-config --exists sdl2
if pkg-config --exists unicorn; then
    unicorn_cflags=$(pkg-config --cflags unicorn)
    unicorn_libs=$(pkg-config --libs unicorn)
elif [[ -f tools/lib/libunicorn.so && -f ../.work/unicorn/usr/include/unicorn/unicorn.h ]]; then
    unicorn_cflags="-I../.work/unicorn/usr/include"
    unicorn_libs="-Ltools/lib -lunicorn"
    export LD_LIBRARY_PATH="$PWD/tools/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
else
    echo "Missing unicorn development headers or library." >&2
    exit 1
fi
display=()
if [[ " $* " == *" --layer "* ]]; then
    display=(-DAVH_VM_DISPLAY target/release/libavh_panel.a -lm -ldl -lpthread)
fi
cc -std=c11 -O3 -Wall -Wextra -Werror $unicorn_cflags $(pkg-config --cflags sdl2) \
    tools/firmware-vm.c "${display[@]}" $unicorn_libs $(pkg-config --libs sdl2) -o out/stock/firmware-vm
exec out/stock/firmware-vm "$@"
