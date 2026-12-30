#!/usr/bin/env bash
# Generate fresh, independent stereo codec fixtures. Optional second argument
# keeps just the framed samples for an ARM VM run in a new directory.
set -euo pipefail
cd "$(dirname "$0")/.."
bin="$(realpath "$1")"
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
if [[ -n ${2:-} ]]; then mkdir "$2"; fi
for rate in 44100 48000; do
    for format in alac16 alac24 aac-lc; do
        case $format in
            alac16) args=(-c:a alac -sample_fmt s16p); frames=352 ;;
            alac24) args=(-c:a alac -sample_fmt s32p); frames=352 ;;
            aac-lc) args=(-c:a aac -profile:a aac_low); frames=3072 ;;
        esac
        ffmpeg -loglevel error -y -f lavfi \
            -i "aevalsrc=0.18*sin(2*PI*440*t)|0.12*sin(2*PI*997*t):s=$rate" \
            -af "atrim=end_sample=$frames" "${args[@]}" "$tmp/test.m4a"
        ffprobe -v error -select_streams a -show_entries packet=size,pos -of csv=p=0 \
            "$tmp/test.m4a" > "$tmp/index"
        count=0
        while IFS=, read -r size pos _; do
            [[ -n $size ]] || continue
            [[ $size =~ ^[0-9]+$ && $pos =~ ^[0-9]+$ ]]
            printf '%08x' "$size" | xxd -r -p
            dd if="$tmp/test.m4a" iflag=skip_bytes,count_bytes skip="$pos" count="$size" status=none
            ((count+=1))
        done < "$tmp/index" >"$tmp/raw"
        ((count > 0))
        if [[ $format == aac-lc ]]; then frames=$((count*1024)); fi
        "$bin" airplay fixtures/avh-settings.json "$format" "$rate" stereo < "$tmp/raw" > "$tmp/pcm"
        [[ $(stat -c%s "$tmp/pcm") == $((frames*4)) ]]
        # Check each output separately so silence or a duplicated channel fails.
        od -An -v -w4 -td2 "$tmp/pcm" | awk '
            { l+=$1*$1; r+=$2*$2; if ($1 != $2) stereo=1 }
            END { exit !(l && r && stereo) }'
        if [[ -n ${2:-} ]]; then cp "$tmp/raw" "$2/$format.$rate"; fi
        echo "$format at $rate Hz passed ($frames stereo frames)"
    done
done
