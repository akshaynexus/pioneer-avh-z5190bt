#!/usr/bin/env bash
# Use the two programs in the saved AVH, without installing or mounting it.
set -euo pipefail
start=$PWD
cd "$(dirname "$0")"
if [[ -f ../tools/build.mk && -f ../Cargo.toml ]];then
    cd ..
    if [[ $(uname -s) == Darwin ]]; then
        if [[ $# == 0 ]]; then exec ./build.sh vm; fi
        if [[ $# == 1 && $1 == --self-test ]]; then exec ./build.sh vm-test; fi
        if [[ $# == 1 && $1 == --now-playing ]]; then
            command -v media-control >/dev/null || { echo 'Install with brew install media-control' >&2; exit 1; }
            export AVH_VM_NOW_PLAYING=1
            exec ./build.sh vm
        fi
        echo "Usage on macOS: tools/run-panel.sh [--self-test|--now-playing]" >&2
        exit 2
    fi
    viewer=target/release/avh-viewer
    [[ -x target/release/pioneer ]] || { echo 'Build the Linux workbench first with ./build.sh release' >&2; exit 1; }
    target/release/pioneer check-pack
elif [[ -f SHA256SUMS && -f BUILD.json ]];then
    viewer=tools/avh-viewer
    sha256sum --quiet --check SHA256SUMS
else
    echo 'Run the copy in the project or a saved build.' >&2; exit 2
fi
if [[ $# -gt 1 ]];then echo 'Usage: run-panel.sh [AUDIO-FILE|--self-test]' >&2;exit 2;fi
unset AVH_TEST_JOC
umask 077
work=$(mktemp -d /tmp/avh-panel.XXXXXXXX)
trap 'rm -rf -- "$work"' EXIT
command -v qemu-arm >/dev/null || { echo 'Install QEMU user emulation with qemu-arm.' >&2;exit 1; }
(cd out/experimental-container && sha256sum --check --quiet SHA256SUMS)
dd if=out/experimental-container/CVJ2791-G.avh of="$work/runtime" bs=512 \
   skip=$((0x225f400/512)) count=$((0x12ec000/512)) status=none
for app in avh-panel avh-audio;do
    tools/bin/unsquashfs -processors 1 -cat "$work/runtime" "opt/avh-lab/$app" > "$work/$app"
    test -s "$work/$app"
    chmod 700 "$work/$app"
done
if [[ ${1:-} == --self-test ]];then
    AVH_TEST_JOC="$PWD/fixtures/openjoc/timestamps.ec3" timeout 90 "$viewer" "$work" "$work/settings.json" --self-test
else
    state=${XDG_STATE_HOME:-$HOME/.local/state}/avh-z5190bt
    mkdir -p "$state"
    [[ -O "$state" && ! -L "$state" && ! -L "$state/settings.json" && ! -L "$state/.lock" ]] || {
        echo 'Choose an owned, non-symlink profile directory.' >&2;exit 1;
    }
    exec 9>"$state/.lock"
    flock -n 9 || { echo 'This profile already has a running panel.' >&2; exit 1; }
    if [[ -n ${AVH_BACKGROUND:-} ]];then
        image=$AVH_BACKGROUND
        if [[ $image != /* ]];then image=$start/$image;fi
        bash tools/import-background.sh "$state" "$image"
    fi
    args=()
    if [[ $# -eq 1 ]];then
        if [[ $1 == /* ]];then args=("$1");else args=("$start/$1");fi
    fi
    "$viewer" "$work" "$state/settings.json" "${args[@]}"
fi
