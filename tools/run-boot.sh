#!/usr/bin/env bash
# Live ARM startup from the packaged filesystem. No installation on the host.
set -euo pipefail
start=$PWD
cd "$(dirname "$0")"
[[ $# -le 1 ]] || { echo 'Usage: run-boot.sh [AUDIO-FILE|--self-test]' >&2; exit 2; }
if [[ -f ../tools/build.mk && -f ../Cargo.toml ]];then
    cd ..
    viewer=target/release/avh-viewer
    target/release/pioneer check-pack
elif [[ -f SHA256SUMS && -f BUILD.json ]];then
    viewer=tools/avh-viewer
    sha256sum --quiet --check SHA256SUMS
else
    echo 'Run the copy in the project or a saved build.' >&2; exit 2
fi
umask 077
work=$(mktemp -d /tmp/avh-boot.XXXXXXXX)
trap 'rm -rf -- "$work"' EXIT
(cd out/experimental-container && sha256sum --check --quiet SHA256SUMS)
source_image=out/experimental-container/CVJ2791-G.avh
if [[ -n ${AVH_BENCH_IMAGE:-} ]];then
    [[ -O $AVH_BENCH_IMAGE && -f $AVH_BENCH_IMAGE && ! -L $AVH_BENCH_IMAGE ]]
    cmp -- "$source_image" "$AVH_BENCH_IMAGE"
    source_image=$AVH_BENCH_IMAGE
fi
dd if="$source_image" of="$work/runtime" bs=512 \
   skip=$((0x225f400/512)) count=$((0x12ec000/512)) status=none
truncate -s 32M "$work/runtime"
echo 'Booting the ARM filesystem. Opening Material Home through the 8.11 media libraries.'
unset AVH_GUEST_CAPTURES AVH_VIEW_PROFILE AVH_TEST_JOC
args=()
if [[ ${1:-} == --self-test ]];then
    if [[ $viewer == target/* ]];then export AVH_GUEST_CAPTURES="$work";fi
    if command -v qemu-arm >/dev/null;then export AVH_TEST_JOC="$PWD/fixtures/openjoc/timestamps.ec3";fi
    args=(--self-test)
else
    state=${XDG_STATE_HOME:-$HOME/.local/state}/avh-z5190bt
    mkdir -p "$state"
    [[ -O "$state" && ! -L "$state" && ! -L "$state/settings.json" && ! -L "$state/.lock" ]] || {
        echo 'Choose an owned, non-symlink profile directory.' >&2;exit 1;
    }
    exec 9>"$state/.lock"
    flock -n 9 || { echo 'Close the other panel before using this profile.' >&2;exit 1; }
    if [[ -n ${AVH_BACKGROUND:-} ]];then
        image=$AVH_BACKGROUND
        if [[ $image != /* ]];then image=$start/$image;fi
        bash tools/import-background.sh "$state" "$image"
    fi
    export AVH_VIEW_PROFILE="$state/settings.json"
    if [[ $# == 1 ]];then
        if [[ $1 == /* ]];then args=("$1");else args=("$start/$1");fi
        [[ -f ${args[0]} ]] || { echo 'Choose a local audio file.' >&2; exit 1; }
    fi
fi
if [[ $# == 1 && ( $1 != --self-test || -n ${AVH_TEST_JOC:-} ) ]];then
    command -v qemu-arm >/dev/null || { echo 'Install qemu-arm to use audio.' >&2;exit 1; }
    tools/bin/unsquashfs -processors 1 -cat "$work/runtime" opt/avh-lab/avh-audio >"$work/avh-audio"
    test -s "$work/avh-audio" && chmod 700 "$work/avh-audio"
fi
rc=0
"$viewer" --boot "$work" "${args[@]}" || rc=$?
if [[ -s $work/boot.log ]]; then
    logs=("$work/boot.log")
    if [[ -s $work/first.log ]];then logs=("$work/first.log" "${logs[@]}");fi
    cat "${logs[@]}" | tr -d '\r\000' | tee "$work/clean.log"
fi
(( rc == 0 )) || exit "$rc"
grep -Fxq 'AVH-BOOT rcS launched the installed Material service on Home' "$work/clean.log"
grep -Fxq 'AVH-LIVE using the booted Material service through Pioneer GStreamer' "$work/clean.log"
grep -Fxq 'AVH-LIVE PASS' "$work/clean.log"
if [[ ${1:-} == --self-test ]];then
    [[ $(grep -Fxc 'AVH-LIVE PASS' "$work/clean.log") == 2 ]]
fi
if [[ -n ${AVH_GUEST_CAPTURES:-} ]];then
    mkdir -p out/boot
    for name in home settings information sound presets equalizer subwoofer display spatial atmos stereo formats theme;do
        [[ $(stat -c %s "$work/$name.uyvy") == 806400 ]]
        ffmpeg -nostdin -v error -f rawvideo -pixel_format uyvy422 -video_size 840x480 \
            -color_range tv -colorspace smpte170m -i "$work/$name.uyvy" -frames:v 1 \
            -pix_fmt rgb24 -threads 1 -c:v png "$work/$name.png"
        mv -T "$work/$name.png" "out/boot/$name.png"
    done
fi
echo 'The virtual receiver has shut down.'
