#!/usr/bin/env bash
# The only target is the private virtual receiver. Do not add a device writer.
set -euo pipefail
umask 077
start=$PWD
cd "$(dirname "$0")"
if [[ -f ../tools/build.mk && -f ../Cargo.toml ]]; then
    cd ..
    tool=target/release/pioneer
    [[ -x $tool && -f out/vm/bench-init.cpio.gz ]] || {
        echo 'Run ./build.sh first to prepare the ARM bench.' >&2; exit 2;
    }
elif [[ -f SHA256SUMS && -f BUILD.json ]]; then
    tool=tools/pioneer
    # A missing or damaged Material file must never block stock recovery.
    # Validate the emulator and observer independently. Rust verifies the
    # original image with a pinned digest before staging or boot selection.
    grep -E '  \./(tools/(pioneer$|boot-vm\.sh$|qemu/)|out/vm/)' SHA256SUMS |
        sha256sum --check --quiet -
    if [[ ${1:-} == apply && ${2:-} == material || ${1:-} == --self-test ]];then
        sha256sum --check --quiet SHA256SUMS
    fi
else
    echo 'Use the launcher in the source tree or a saved build.' >&2; exit 2
fi
unset AVH_BENCH_IMAGE
if [[ $# -eq 1 && $1 == --self-test ]]; then
    work=$(mktemp -d /tmp/avh-update.XXXXXXXX)
    trap 'rm -rf -- "$work"' EXIT
    export XDG_STATE_HOME=$work
    state="$work/avh-z5190bt/bench-811"
    # The real profile stays outside this disposable installation.
    "$tool" bench status | grep -Fx 'AVH-SELECTED none'
    "$tool" bench apply material
    cmp "$state/current.img" out/experimental-container/CVJ2791-G.avh
    "$tool" bench status | grep -F 'AVH-SELECTED material '
    "$tool" bench run --self-test
    "$tool" bench apply stock
    cmp "$state/current.img" firmware/CVJ2791-G.avh
    "$tool" bench status | grep -F 'AVH-SELECTED stock '
    "$tool" bench run
    echo 'AVH-RESTORE PASS • Both installations cold-booted. Stock readback is byte-identical to Pioneer 8.11.'
    exit
fi
case "${1:-}" in
    apply) [[ $# == 2 && ( $2 == stock || $2 == material ) ]] || set -- ;;
    status) [[ $# == 1 ]] || set -- ;;
    run)
        if [[ $# == 2 && $2 != --self-test && $2 != /* ]];then
            set -- run "$start/$2"
        elif [[ $# -gt 2 ]];then set --;fi
        ;;
    *) set --;;
esac
if [[ $# -eq 0 ]];then
    echo 'Local ARM bench only. Usage: bench-update.sh apply material | apply stock | status | run [song] | --self-test' >&2
    exit 2
fi
exec "$tool" bench "$@"
