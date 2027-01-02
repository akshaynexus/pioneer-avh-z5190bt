#!/bin/sh
# All sockets and mode switches live in a temporary, private directory.
set -eu
src=$(cd "$(dirname "$0")" && pwd)
stock=
if [ "$#" -eq 1 ]; then
    stock=$(cd "$1" && pwd)
fi
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
compile() {
    if [ -z "$stock" ]; then
        "${CC:-cc}" -std=c11 -O2 -fPIC -I"$src" -L. -Wl,-rpath,'$ORIGIN' "$@" -ldl -pthread
        return
    fi
    if [ "$1" != -shared ]; then
        set -- -Wl,--dynamic-linker=/lib/ld-linux-armhf.so.3 "$src/build/arm/avh_arm_crt.o" "$@"
    fi
    "${CC:-clang}" --target=armv7a-linux-gnueabihf -march=armv7-a -mfpu=vfpv3-d16 \
        -mfloat-abi=hard -mno-unaligned-access -std=c11 -O2 -fPIC -nostdlib -fuse-ld=lld \
        -Wl,-T,"$src/avh_arm_glibc219.ld" -Wl,--hash-style=both -Wl,-z,max-page-size=0x1000 \
        -L. "$@" "$stock/lib/libdl.so.2" "$stock/lib/libpthread.so.0" "$stock/lib/libc.so.6" -Wl,--as-needed "$stock/lib/ld-linux-armhf.so.3"
}
exercise() {
    library=$1
    shift
    if [ -n "$stock" ]; then
        "${QEMU_ARM:-qemu-arm}" -cpu cortex-a9 -L "$stock" -E LD_LIBRARY_PATH=.:/lib:/usr/lib \
            -E "LD_PRELOAD=$library" "$@"
    else
        LD_PRELOAD="$library" "$@"
    fi
}
compile -shared -DAVH_VOLUME_MOCK "$src/test_phone_volume.c" "$src/mock_isc.c" "$src/mock_bt_stack.c" -o libmock_volume.so
compile -shared -DAVH_SPP_PROFILES=0 -DAVH_VOLUME_NAME="\"vol-$$\"" -DAVH_SPP_BYPASS='"./vol-bypass"' \
    "$src/avh_bt_spp.c" -o libavh_volume_bt.so
compile -shared -DAVH_VOLUME_NAME="\"vol-$$\"" "$src/avh_isc_bridge.c" -o libavh_volume_isc.so
compile "$src/test_phone_volume.c" -lmock_volume -o test_volume
exercise ./libavh_volume_bt.so:./libavh_volume_isc.so ./test_volume

compile -shared -DAVH_DIAG_MOCK "$src/test_diag.c" "$src/mock_isc.c" -o libmock_diag.so
compile -shared -DAVH_DIAG_LOG='"./diag.log"' -DAVH_DIAG_STATUS='"./diag-status"' -DAVH_DIAG_PROFILE='"./diag-profile"' \
    "$src/avh_isc_bridge.c" -o libavh_diag_isc.so
compile "$src/test_diag.c" -lmock_diag -o test_diag
exercise ./libavh_diag_isc.so ./test_diag

sh "$src/test-export.sh" "$src" "$stock"

compile -shared "$src/mock_bt_stack.c" -o libmock_bt_stack.so
compile -shared -DAVH_BT_TEST -DAVH_SPP_PROFILES=3 -DAVH_SPP_SOCKET='"./spp"' -DAVH_SPP_BYPASS='"./bypass"' \
    "$src/avh_bt_spp.c" -o libavh_bt_spp.so
compile "$src/test_bt_spp.c" -lmock_bt_stack -o test_bt
exercise ./libavh_bt_spp.so ./test_bt
exercise ./libavh_bt_spp.so ./test_bt bypass
compile -shared -DAVH_BT_TEST -DAVH_SPP_SOCKET='"./spp"' -DAVH_SPP_BYPASS='"./bypass"' \
    "$src/avh_bt_spp.c" -o libavh_android.so
exercise ./libavh_android.so ./test_bt android

compile -shared -DAVH_BUILD_MOCK_LIBUSB "$src/test_aap_bus.c" -o libmock_usb.so
compile -shared -DAVH_AAP_BYPASS_PATH='"./bypass"' "$src/avh_aap_bus.c" -o libavh_aap_bus.so
compile -DAVH_TEST_WITH_MOCK_SO "$src/test_aap_bus.c" -lmock_usb -o test_usb
exercise ./libavh_aap_bus.so ./test_usb

compile -shared -DAVH_BUILD_MOCK_FUNCMNG_USB "$src/test_funcmng_usb.c" "$src/mock_isc.c" -o libmock_funcmng_usb.so
compile -shared -DAVH_FUNCMNG_BYPASS_PATH='"./fm-bypass"' "$src/avh_isc_bridge.c" -o libavh_funcmng_isc.so
compile "$src/test_funcmng_usb.c" -lmock_funcmng_usb -o test_funcmng_usb
exercise ./libavh_funcmng_isc.so ./test_funcmng_usb

compile -shared -DAVH_BUILD_MOCK_AIRPLAY "$src/test_aap_bus.c" -o libmock_airplay.so
compile -shared -DAVH_AIRPLAY_BYPASS_PATH='"./bypass"' -DAVH_CARPLAY_IFACE_PATH='"./iface"' \
    "$src/avh_airplay_iface.c" -o libavh_airplay_iface.so
compile -DAVH_TEST_AIRPLAY "$src/test_aap_bus.c" -lmock_airplay -o test_apple
exercise ./libavh_airplay_iface.so ./test_apple

compile -shared -DAVH_MOCK_ACCESSORY "$src/test_accessory.c" -o libmock_accessory.so
compile -shared -DAVH_ACCESSORY_PATH='"./identity"' -DAVH_ACCESSORY_BYPASS='"./skip"' -DAVH_ACCESSORY_SAVED='"./saved"' \
    "$src/avh_accessory.c" -o libavh_accessory.so
if [ -n "$stock" ] && [ -f "$stock/usr/lib/libiap_middleware_dio.so" ]; then
    compile -DAVH_STOCK_ID "$src/test_accessory.c" -lmock_accessory -o test_accessory
else
    compile "$src/test_accessory.c" -lmock_accessory -o test_accessory
fi
exercise ./libavh_accessory.so ./test_accessory
