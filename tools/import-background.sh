#!/usr/bin/env bash
# Called after locking the local state directory. The guest accepts exactly
# one raw RGB frame. It receives neither a filename nor an image decoder.
set -euo pipefail
state=$1
source_image=$2
[[ -O $state && ! -L $state && ! -L $state/wallpaper.rgb && -f $source_image ]] ||
  { echo 'Choose an image file and owned state directory.' >&2; exit 1; }
tmp=$(mktemp "$state/.wallpaper.XXXXXXXX")
trap 'rm -f -- "$tmp"' EXIT
ffmpeg -nostdin -v error -threads 1 -filter_threads 1 -protocol_whitelist file,pipe \
    -i "$source_image" -map 0:v:0 -frames:v 1 -vf 'scale=840:480:force_original_aspect_ratio=increase,crop=840:480' \
    -pix_fmt rgb24 -threads 1 -f rawvideo pipe:1 >"$tmp"
test "$(stat -c %s "$tmp")" -eq 1209600
mv -fT "$tmp" "$state/wallpaper.rgb"
echo 'Image ready under Display & touch → Background & clock.'
