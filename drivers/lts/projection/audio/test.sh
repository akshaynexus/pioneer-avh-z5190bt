#!/bin/sh
# SPDX-License-Identifier: GPL-2.0-only
# Run after the emulated ISC and PCM drivers have loaded.
set -eu
app=/bin/avh-phone-audio
input=/phone-audio/stereo.raw
expect='frames=513 bytes=2052 fnv1a32=caf76982'
verify() {
    mode=$1
    shift
    out=$("$app" "$@" < "$input")
    echo "Phone audio $out"
    [ "$out" = "mode=$mode $expect" ]
}
verify check --check
if "$app" --check </dev/null 2>/dev/null; then exit 1; fi
if printf 'abc' | "$app" --check 2>/dev/null; then exit 1; fi
if "$app" --play default < "$input" 2>/dev/null; then exit 1; fi
verify android-auto --play android-auto
# This binary links only ALSA and glibc. A different process must receive
# its PREPARE and validate both the route and actual controller RAM bytes.
player=/bin/avh-phone-pcm
if "$player" --peer android-auto < "$input" 2>/dev/null; then exit 1; fi
for protocol in android-auto carplay; do
    "$app" --peer "$protocol" <"$input" &
    peer=$!
    out=$("$player" --play "$protocol" <"$input")
    wait "$peer"
    [ "$out" = "mode=$protocol $expect" ]
done
echo AVH-PHONE-ALSA-PASS
# End a running stream mid-frame. A new owner must see its own prepare first.
if { busybox cat "$input" "$input" "$input" "$input" "$input"; printf X; } |
    "$app" --play android-auto 2>/dev/null; then exit 1; fi
verify carplay --play carplay
# Exceed the four-period ALSA buffer and finish with five stereo frames.
out=$(busybox cat "$input" "$input" "$input" "$input" "$input" | "$app" --play android-auto)
echo "Phone audio pipe $out"
[ "$out" = "mode=android-auto frames=2565 bytes=10260 fnv1a32=3319e272" ]
echo AVH-PHONE-AUDIO-PASS
