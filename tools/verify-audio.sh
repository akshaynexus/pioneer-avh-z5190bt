#!/usr/bin/env bash
# Compare the desktop CLI against the corresponding ARM app under qemu-user.
set -euo pipefail
cd "$(dirname "$0")/.."
work=$(mktemp -d "${TMPDIR:-/tmp}/avh-audio.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
settings=fixtures/avh-settings.json
demo=fixtures/openjoc/timestamps.ec3
ffmpeg -nostdin -v error -f lavfi -i 'aevalsrc=0.22*sin(2*PI*73*t)|0.2*sin(2*PI*997*t):s=48000:d=0.25' \
    -c:a pcm_s16le "$work/stereo.wav"
ffmpeg -nostdin -v error -i "$work/stereo.wav" -f s16le "$work/in.pcm"
jq '.details={center_db:2,height_db:-6,surround_db:-3,rear_lag:3}' "$settings" >"$work/space.json"
jq '.details={joc_layout:1}' "$settings" >"$work/bed.json"
jq '.details={atmos_mode:1}' "$settings" >"$work/stereo.json"
for arch in host arm;do
    if [[ $arch == host ]];then app=(target/release/avh-audio);else app=(qemu-arm out/avh-audio-armv7);fi
    prefix="$work/$arch"
    "${app[@]}" tune "$work/stereo.wav" "$settings" A 4.1 "$prefix-mix.wav"
    "${app[@]}" stream "$settings" 48000 4.1 < "$work/in.pcm" > "$prefix-live.pcm"
    "${app[@]}" joc "$demo" 5.1.4 "$prefix-joc.wav"
    "${app[@]}" joc-usb fixtures/openjoc/left.ec3 "$prefix-usb.wav"
    if "${app[@]}" joc-usb fixtures/openjoc/right.ec3 "$prefix-usb.wav" 2>/dev/null; then
        echo 'JOC export overwrote an existing file' >&2
        exit 1
    fi
    if "${app[@]}" joc-usb "$work/in.pcm" "$prefix-invalid.wav" 2>/dev/null; then
        echo 'Raw PCM accepted as JOC' >&2
        exit 1
    fi
    test ! -e "$prefix-invalid.wav"
    "${app[@]}" cabin "$demo" "$settings" A "$prefix-cabin.wav"
    "${app[@]}" cabin "$demo" "$work/bed.json" B "$prefix-bed.wav"
    "${app[@]}" monitor "$demo" "$settings" >"$prefix-monitor.pcm"
    "${app[@]}" monitor "$demo" "$work/space.json" >"$prefix-space.pcm"
    test "$(stat -c %s "$prefix-space.pcm")" -eq $((9248*4))
    if cmp -s "$prefix-monitor.pcm" "$prefix-space.pcm";then
        echo 'Spatial settings did not change monitor output' >&2
        exit 1
    fi
    if "${app[@]}" monitor "$demo" "$work/stereo.json" >"$prefix-off.pcm" 2>"$prefix-off.log";then
        echo 'Requested stereo but object renderer started' >&2
        exit 1
    fi
    test ! -s "$prefix-off.pcm"
    grep -Fq 'Local JOC is off' "$prefix-off.log"
done
for suffix in mix.wav live.pcm joc.wav usb.wav cabin.wav bed.wav monitor.pcm space.pcm;do
    cmp "$work/host-$suffix" "$work/arm-$suffix"
    printf 'Host/ARM identical • %s • ' "$suffix"
    sha256sum < "$work/host-$suffix" | cut -d' ' -f1
done
test "$(stat -c %s "$work/arm-live.pcm")" -eq $((12000*5*2))
for format in mix:5:12000 joc:10:9248 usb:2:1568 cabin:5:9248 bed:5:9248;do
    IFS=: read -r name channels frames <<< "$format"
    summary=$(ffprobe -v error -select_streams a:0 -show_entries stream=sample_rate,channels,duration_ts \
        -of csv=p=0 "$work/arm-$name.wav")
    [[ $summary == "48000,$channels,$frames" ]] || { echo "Unexpected $name stream $summary" >&2;exit 1; }
done
echo 'Audio checks passed on generated tones and the local synthetic JOC fixture.'
