#!/usr/bin/env bash
# SPDX-License-Identifier: LGPL-2.1-or-later
# Synthetic frames only. libx264 is a host-side fixture generator.
set -euo pipefail
[[ $# == 1 || $# == 2 ]] || { echo "Usage: $0 OUTPUT.h264 [baseline|high]" >&2; exit 2; }
profile=${2:-high}
case "$profile" in
    baseline) bframes=0 ;;
    high) bframes=2 ;;
    *) echo "Unexpected H.264 profile" >&2; exit 2 ;;
esac
exec ffmpeg -nostdin -loglevel error -y -f lavfi -i testsrc2=size=800x480:rate=30 \
    -frames:v 6 -pix_fmt yuv420p -c:v libx264 -threads 1 -preset medium -profile:v "$profile" \
    -bf "$bframes" -x264-params 'b-adapt=0:repeat-headers=1:annexb=1' -f h264 "$1"
