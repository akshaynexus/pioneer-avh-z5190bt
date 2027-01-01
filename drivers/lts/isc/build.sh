#!/usr/bin/env bash
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$1 kernel=$2 work=$3
mkdir -p "$work"
"$here/reference.sh" "$work" "$4"
cp "$here/../board/gerda-memory.h" "$here"/{Makefile,isc.h,table.h,transport.c,memory.c,peer.c,peer.h} "$work/"
make -s -j"${JOBS:-$(nproc)}" -C "$kernel" ARCH=arm LLVM=1 M="$work" KCFLAGS="${KCFLAGS:-} -mno-unaligned-access" W=1 modules
install -m644 "$work/iscdrv.ko" "$root/lib/"
clang --target=armv7-linux-gnueabihf -march=armv7-a -mno-unaligned-access -Os \
    -I"$work" -fuse-ld=lld -Wall -Wextra -Werror -nostdlib -fno-stack-protector \
    -Wl,--dynamic-linker=/lib/ld-linux-armhf.so.3 -Wl,-z,noexecstack \
    "$here/conformance.c" "$root/lib/libisc.so" "$root/lib/libc.so.6" \
    -o "$root/bin/isc-test"
# Use the same private libcom and GLib installation as the OMX test.
# libcom has no SONAME, so link it by name to avoid a host path in DT_NEEDED.
echo "ee65e788b148d76e55ba47241f96312f27e872fcaa061e7a0ebc9ebeef58bbc0  $4/usr/lib/libcom.so" | sha256sum -c --quiet -
clang --target=armv7-linux-gnueabihf -march=armv7-a -mno-unaligned-access -Os \
    -fuse-ld=lld -Wall -Wextra -Werror -nostdlib -fno-stack-protector \
    -Wl,--dynamic-linker=/lib/ld-linux-armhf.so.3 -Wl,-z,noexecstack \
    "$here/com-test.c" -L"$4/usr/lib" -l:libcom.so \
    "$root/lib/libisc.so" "$root/lib/libc.so.6" -o "$root/bin/isc-com-test"
