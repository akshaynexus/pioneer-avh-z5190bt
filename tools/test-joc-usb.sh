#!/usr/bin/env bash
# Exercise the original GStreamer 0.10 playback stack in user emulation.
# Supply a local extracted stock rootfs. No ALSA device or USB mount is used.
set -euo pipefail
root=$(realpath -e "${1:?Usage: test-joc-usb.sh STOCK_ROOTFS}")
cd "$(dirname "$0")/.."
work=$(mktemp -d "${TMPDIR:-/tmp}/avh-joc.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
work=$(realpath "$work")
plugins=$root/usr/lib/gstreamer-0.10
player=$root/usr/bin/gst-launch-0.10
[[ -x "$player" && -f "$plugins/libgstwavparse.so" ]]
for side in left right; do
    wav=$work/$side.wav
    OPENJOC_POINT_PANNING=objects target/release/avh-audio joc-usb \
        "fixtures/openjoc/$side.ec3" "$wav"
    # Keep even the plugin scanner's registry in scratch. playbin2 selects
    # wavparse and the output format as it would during file playback.
    uri=$(python3 -c 'import pathlib,sys; print(pathlib.Path(sys.argv[1]).as_uri())' "$wav")
    (
        cd "$work"
        timeout 30 qemu-arm -cpu cortex-a9 -L "$root" \
            -E "LD_LIBRARY_PATH=$root/lib:$root/usr/lib:$plugins" \
            -E "GST_PLUGIN_SYSTEM_PATH=$plugins" -E GST_PLUGIN_PATH= \
            -E "GST_REGISTRY=$work/registry.bin" -E GST_REGISTRY_FORK=no \
            -E "HOME=$work" "$player" playbin2 "uri=$uri" \
            "audio-sink=filesink location=$side.raw" video-sink=fakesink
    )
done
python3 - "$work" <<'PY'
from pathlib import Path
import struct, sys, wave

folder = Path(sys.argv[1])
signals = []
for index, side in enumerate(("left", "right")):
    with wave.open(str(folder / (side + ".wav"))) as wav:
        assert wav.getparams()[:4] == (2, 2, 48000, 1568)
        expected = wav.readframes(1568)
    actual = (folder / (side + ".raw")).read_bytes()
    assert actual == expected, side
    pairs = list(struct.iter_unpack("<hh", actual))
    assert all(pair[1-index] == 0 for pair in pairs), side
    signals.append([pair[index] for pair in pairs])
assert any(signals[0]) and signals[0] == signals[1]
print("Stock ARM playbin2 preserved both object positions and every PCM sample.")
PY
