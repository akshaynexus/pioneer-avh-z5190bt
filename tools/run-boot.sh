#!/usr/bin/env bash
# Live ARM startup from the packaged filesystem. No installation on the host.
set -euo pipefail
start=$PWD
cd "$(dirname "$0")"
unset AVH_PANEL_KERNEL
captures=out/boot
cpus=2
if [[ ${1:-} == --linux-3 || ${1:-} == --linux-6 ]]; then
    export AVH_PANEL_KERNEL=${1#--linux-}
    captures=out/boot-linux-$AVH_PANEL_KERNEL
    shift
fi
if [[ ${AVH_PANEL_GERDA:-0} == 1 ]]; then
    [[ ${AVH_PANEL_KERNEL:-} == 6 ]] || { echo "The Gerda panel requires --linux-6" >&2; exit 2; }
    captures=out/boot-gerda-6
    cpus=1
fi
[[ $# -le 1 ]] || { echo 'Usage: run-boot.sh [--linux-3|--linux-6] [AUDIO-FILE|--self-test]' >&2; exit 2; }
if [[ -f ../tools/build.mk && -f ../Cargo.toml ]];then
    cd ..
    viewer=target/release/avh-viewer
    if [[ -z ${AVH_PANEL_KERNEL:-} ]]; then target/release/pioneer check-pack; fi
elif [[ -f SHA256SUMS && -f BUILD.json ]];then
    [[ -z ${AVH_PANEL_KERNEL:-} ]] || { echo 'Linux lab launches need the source tree.' >&2; exit 2; }
    viewer=tools/avh-viewer
    sha256sum --quiet --check SHA256SUMS
else
    echo 'Run the copy in the project or a saved build.' >&2; exit 2
fi
umask 077
# Parallel NOR trials may use several GiB. Respect a private temporary
# volume while leaving room for the display socket in sockaddr_un.
base=${TMPDIR:-/tmp}
if [[ ! $base =~ ^/[a-zA-Z0-9_+./-]{1,72}$ ]]; then base=/tmp; fi
export TMPDIR=${base%/}
work=$(mktemp -d "$TMPDIR/avh-boot.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
if [[ -n ${AVH_PANEL_KERNEL:-} ]]; then
    [[ -z ${AVH_BENCH_IMAGE:-} ]] || { echo 'Unset AVH_BENCH_IMAGE for Linux panel tests.' >&2; exit 2; }
    expected=$(jq -er 'select(.artifact=="avh-runtime.squashfs" and .flashable==false and .test_programs==false) | .sha256' analysis/runtime-image.json)
    [[ $expected =~ ^[0-9a-f]{64}$ ]]
    cp out/avh-runtime.squashfs "$work/runtime"
    echo "$expected  $work/runtime" | sha256sum --quiet --check -
    echo "Linux $AVH_PANEL_KERNEL panel, runtime SHA-256 $expected"
else
    (cd out/experimental-container && sha256sum --check --quiet SHA256SUMS)
    source_image=out/experimental-container/CVJ2791-G.avh
    if [[ -n ${AVH_BENCH_IMAGE:-} ]];then
        [[ -O $AVH_BENCH_IMAGE && -f $AVH_BENCH_IMAGE && ! -L $AVH_BENCH_IMAGE ]]
        cmp -- "$source_image" "$AVH_BENCH_IMAGE"
        source_image=$AVH_BENCH_IMAGE
    fi
    dd if="$source_image" of="$work/runtime" bs=512 \
       skip=$((0x225f400/512)) count=$((0x12ec000/512)) status=none
fi
truncate -s 32M "$work/runtime"
if [[ -n ${AVH_PANEL_KERNEL:-} && ${1:-} == --self-test ]]; then
    tools/boot-vm.sh --panel-test "$work"
fi
echo 'Booting the ARM filesystem. Opening Material Home through the 8.11 media libraries.'
unset AVH_GUEST_CAPTURES AVH_VIEW_PROFILE AVH_TEST_JOC
args=()
if [[ ${1:-} == --self-test ]];then
    if [[ $viewer == target/* ]];then export AVH_GUEST_CAPTURES="$work";fi
    if command -v qemu-arm >/dev/null;then export AVH_TEST_JOC="$PWD/fixtures/openjoc/timestamps.ec3";fi
    args=(--self-test)
else
    state=${XDG_STATE_HOME:-$HOME/.local/state}/avh-z5190bt
    if [[ -n ${AVH_PANEL_KERNEL:-} ]]; then state="$state-linux-$AVH_PANEL_KERNEL"; fi
    if [[ $cpus == 1 ]]; then state="$state-gerda"; fi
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
if [[ -n ${AVH_PANEL_KERNEL:-} ]]; then
    release=3.14.19
    if [[ $AVH_PANEL_KERNEL == 6 ]]; then release=6.18.71-avh-lab; fi
    for file in "${logs[@]}"; do
        tr -d '\r\000' < "$file" | grep -Fx "AVH-PANEL kernel $release" >/dev/null
        tr -d '\r\000' < "$file" | grep -Fx "AVH-PANEL cpus $cpus" >/dev/null
        if [[ $AVH_PANEL_KERNEL == 6 && ${AVH_LTS_INIT:-native} == native ]]; then
            tr -d '\r\000' < "$file" | grep -Fx 'AVH-BOOT Linux 6 init handed off to BusyBox with kernel random devices' >/dev/null
        else
            tr -d '\r\000' < "$file" | grep -Fx 'AVH-BOOT original Panasonic init handed off to BusyBox on read-only AVH root' >/dev/null
        fi
        if [[ $cpus == 1 ]]; then
            tr -d '\r\000' < "$file" | grep -Fx AVH-GERDA-PANEL-ROOT-PASS >/dev/null
        elif [[ $AVH_PANEL_KERNEL == 6 && ${AVH_LTS_INIT:-native} == native && ${AVH_LTS_STORAGE:-virtio} == virtio ]]; then
            tr -d '\r\000' < "$file" | grep -Fx AVH-VIRTIO-PANEL-ROOT-PASS >/dev/null
        elif grep -aq 'AVH-VIRTIO-PANEL-ROOT-PASS' "$file"; then
            echo 'Unexpected virtio root on the reference panel' >&2
            exit 1
        fi
    done
fi
grep -Fxq 'AVH-BOOT rcS launched the installed Material service on Home' "$work/clean.log"
grep -Fxq 'AVH-LIVE using the booted Material service through Pioneer GStreamer' "$work/clean.log"
grep -Fxq 'AVH-LIVE PASS' "$work/clean.log"
if [[ ${1:-} == --self-test ]];then
    [[ $(grep -Fxc 'AVH-LIVE PASS' "$work/clean.log") == 2 ]]
    if [[ ${AVH_PANEL_KERNEL:-} == 6 && ${AVH_PANEL_RETAIN:-0} == 1 ]]; then
        [[ $(grep -Fxc 'AVH-MAPPED-RETENTION-PASS' "$work/clean.log") == 2 ]]
    fi
fi
if [[ -n ${AVH_GUEST_CAPTURES:-} ]];then
    if [[ -n ${AVH_BENCH_CAPTURE:-} ]]; then
        # A concurrent comparison needs a private set of raw frame hashes.
        captures=$AVH_BENCH_CAPTURE
        mkdir -- "$captures"
    else
        mkdir -p "$captures"
    fi
    : >"$work/frames.sha256"
    for name in home settings information sound presets equalizer subwoofer display spatial atmos stereo crossover formats theme;do
        [[ $(stat -c %s "$work/$name.uyvy") == 806400 ]]
        # Compare actual guest output. The live clock can cross a minute
        # boundary between runs, so only Home excludes its first 80 lines.
        first=1
        if [[ $name == home ]]; then first=$((1 + 840*80*2)); fi
        signature=$(tail -c +"$first" "$work/$name.uyvy" | sha256sum)
        printf '%s  %s\n' "${signature%% *}" "$name" >>"$work/frames.sha256"
        if [[ -n ${AVH_BENCH_CAPTURE:-} ]]; then continue; fi
        ffmpeg -nostdin -v error -f rawvideo -pixel_format uyvy422 -video_size 840x480 \
            -color_range tv -colorspace smpte170m -i "$work/$name.uyvy" -frames:v 1 \
            -pix_fmt rgb24 -threads 1 -c:v png "$work/$name.png"
        mv -T "$work/$name.png" "$captures/$name.png"
    done
    mv -T "$work/frames.sha256" "$captures/frames.sha256"
fi
echo 'The virtual receiver has shut down.'
