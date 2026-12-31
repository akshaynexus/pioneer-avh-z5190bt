#!/usr/bin/env bash
# Host-only emulator. No device or disk passthrough.
set -euo pipefail
cd "$(dirname "$0")/.."
source tools/host-env.sh
mkdir -p out/stock
printf '%s  %s\n' f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269 firmware/CVJ2791-G.avh | sha256sum -c -
pkg-config --exists sdl2
if pkg-config --atleast-version=2 unicorn; then
    unicorn_cflags=$(pkg-config --cflags unicorn)
    unicorn_libs=$(pkg-config --libs unicorn)
elif [[ $(uname -s) == Linux && $(uname -m) == x86_64 ]]; then
    if [[ ! -r tools/lib/libunicorn.so || ! -r tools/include/unicorn/unicorn.h ]]; then
        tools/get-tools.sh --unicorn-only
    fi
    unicorn_cflags="-Itools/include"
    unicorn_libs="-Ltools/lib -lunicorn"
    export LD_LIBRARY_PATH="$PWD/tools/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
else
    echo "Install the Unicorn 2 development headers and library for pkg-config." >&2
    exit 1
fi
display=()
if [[ " $* " == *" --layer "* ]]; then
    display=(-DAVH_VM_DISPLAY target/release/libavh_panel.a -lm -ldl -lpthread)
fi
cc -std=c11 -O3 -Wall -Wextra -Werror $unicorn_cflags $(pkg-config --cflags sdl2) \
    tools/firmware-vm.c "${display[@]}" $unicorn_libs $(pkg-config --libs sdl2) -o out/stock/firmware-vm
exec out/stock/firmware-vm "$@"
