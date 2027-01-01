#!/bin/sh
# The store, sockets and stand-in /data live in a temporary, private directory.
# With a stock rootfs argument, build and run the same chain as ARM.
set -eu
src=$(cd "$(dirname "$0")" && pwd)
stock=
if [ "$#" -eq 1 ]; then
    stock=$(cd "$1" && pwd)
fi
work=$(mktemp -d)
trap 'pkill -f "$work/prefsd" || true; rm -rf "$work"' EXIT
cd "$work"
mkdir conf
compile() {
    if [ -z "$stock" ]; then
        "${CC:-cc}" -std=c11 -O2 -Wall -Wextra -Werror -fPIC -I"$src" -L. -Wl,-rpath,'$ORIGIN' "$@" -ldl
        return
    fi
    if [ "$1" != -shared ]; then
        set -- -Wl,--dynamic-linker=/lib/ld-linux-armhf.so.3 "$src/build/arm/avh_arm_crt.o" "$@"
    fi
    "${CC:-clang}" --target=armv7a-linux-gnueabihf -march=armv7-a -mfpu=vfpv3-d16 \
        -mfloat-abi=hard -mno-unaligned-access -std=c11 -O2 -Wall -Wextra -Werror -fPIC \
        -nostdlib -fuse-ld=lld -Wl,-T,"$src/avh_arm_glibc219.ld" -Wl,--hash-style=both \
        -Wl,-z,max-page-size=0x1000 -I"$src" -L. "$@" "$stock/lib/libdl.so.2" \
        "$stock/lib/libc.so.6" -Wl,--as-needed "$stock/lib/ld-linux-armhf.so.3"
}
name="-DAVH_PREFS_NAME=\"prefs-$$\""
compile -shared -DAVH_PREFS_MOCK "$src/test_prefs.c" -o libmock_prefs.so
compile -shared "$src/mock_isc.c" -o libmock_isc_read.so
compile -shared "$name" "$src/avh_isc_bridge.c" -o libavh_prefs_isc.so
compile "$name" -DAVH_PREFS_MOUNTS='"mounts"' -DAVH_PREFS_DIR='"conf"' "$src/avh_prefsd.c" -o prefsd
compile "$src/test_prefs.c" -L. -lmock_isc_read -o test_prefs
run() {
    preload=$1
    shift
    if [ -n "$stock" ]; then
        "${QEMU_ARM:-qemu-arm}" -cpu cortex-a9 -L "$stock" -E LD_LIBRARY_PATH=.:/lib:/usr/lib \
            -E "LD_PRELOAD=$preload" "$@"
    else
        LD_PRELOAD="$preload" "$@"
    fi
}
# Start as the init script does: the call returns with the socket listening
# and the store running in the background. A second instance must fail.
run ./libmock_prefs.so "$work/prefsd"
if run ./libmock_prefs.so "$work/prefsd" -f; then
    echo 'A second preference store must not start.' >&2
    exit 1
fi
run ./libavh_prefs_isc.so:./libmock_isc_read.so ./test_prefs
test "$(stat -c %a conf/avh-prefs.bin)" = 600
