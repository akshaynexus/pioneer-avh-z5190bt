#!/bin/sh
# SPDX-License-Identifier: GPL-2.0-only
# Run after the emulated ISC and PCM drivers have loaded.
set -eu
set -o pipefail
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
    # stdout carries PCM from the controller into the unmodified player.
    # Both exit statuses matter, including a controller error after EOF.
    out=$("$app" --peer-xrun "$protocol" <"$input" | "$player" --play "$protocol")
    [ "$out" = "mode=$protocol frames=2049 bytes=8196 fnv1a32=fc6be182" ]
done
echo AVH-PHONE-XRUN-PASS
# Cross the four-period ALSA ring in the standalone player, too. The
# controller checks all six slots independently of the player's checksum.
stream() {
    busybox cat "$input" "$input" "$input" "$input" "$input"
}
stream | "$app" --peer android-auto &
peer=$!
out=$(stream | "$player" --play android-auto)
wait "$peer"
[ "$out" = "mode=android-auto frames=2565 bytes=10260 fnv1a32=3319e272" ]
echo AVH-PHONE-ALSA-PASS
# This opt-in run takes 5.5 seconds of real playback. Wrap both the
# controller's 1 MiB window and the ALSA ring, then pad one final frame.
if [ "${1:-}" = --window ]; then
    fixture=$(busybox mktemp /tmp/audio-window.XXXXXX)
    trap 'busybox rm -f "$fixture"' EXIT
    set -- "$input"
    for _ in 1 2 3 4 5 6 7 8 9; do set -- "$@" "$@"; done
    busybox cat "$@" "$input" >"$fixture"
    "$app" --peer carplay <"$fixture" &
    peer=$!
    out=$("$player" --play carplay <"$fixture")
    wait "$peer"
    echo "Phone audio wrap $out"
    [ "$out" = "mode=carplay frames=263169 bytes=1052676 fnv1a32=8a966182" ]
    echo AVH-PHONE-WINDOW-PASS
fi
# End a running stream mid-frame. A new owner must see its own prepare first.
if { stream; printf X; } |
    "$app" --play android-auto 2>/dev/null; then exit 1; fi
verify carplay --play carplay
# Exceed the four-period ALSA buffer and finish with five stereo frames.
out=$(stream | "$app" --play android-auto)
echo "Phone audio pipe $out"
[ "$out" = "mode=android-auto frames=2565 bytes=10260 fnv1a32=3319e272" ]
echo AVH-PHONE-AUDIO-PASS
