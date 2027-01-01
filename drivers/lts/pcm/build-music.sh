#!/usr/bin/env bash
# Use the production ARM DSP and ISC interposers with the stock ARM libraries.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$1 stock=$2 work=$3
alsa=$stock/usr/lib/libasound.so.2.0.0
echo "e6e47f206e19600098c7b663db741ac6424f0e7c9c8c62c2c13ca23600576f5d  $alsa" | sha256sum -c -
install -m755 "$alsa" "$root/lib/libasound.so.2"
mkdir -p "$work"
cp "$here"/music{.mk,-test.c} "$work/"
cp "$here/../../../linux-dap/"{Makefile,avh_arm_crt.S,avh_arm_glibc219.ld,avh*.h,avh_dap_{dsp,alsa}.c,avh_isc_bridge.c} "$work/"
make -s -j"${JOBS:-$(nproc)}" -C "$work" -f Makefile -f music.mk ARM_SYSROOT="$root" \
    build/arm/{libavh_dap.so,libavh_isc_bridge.so,music-test}
install -m755 "$work"/build/arm/libavh_{dap,isc_bridge}.so "$root/lib/"
install -m755 "$work/build/arm/music-test" "$root/bin/"
# Keep the stock endpoint names. Resolve each Gerda card by ID because
# the built-in VExpress card can occupy a numeric slot first.
cat > "$root/audio24/alsa.conf" <<'EOF'
pcm.hw {
    @args [ CARD DEV ]
    @args.CARD { type integer }
    @args.DEV { type integer }
    type hw
    card { @func concat strings [ "gerda" $CARD ] }
    device $DEV
}
EOF
