#!/usr/bin/env bash
# Receiver application and offline lab. No mounted volumes, USB or flash writes.
set -euo pipefail
cd "$(dirname "$0")"
source tools/host-env.sh
if [[ $# -gt 1 ]];then echo "Usage: $0 [receiver|receiver-native|receiver-image|release|firmware|compression|startup|ui|apps|kernel|linux-lts|linux-lts-test|test|lint|replay|assemble|vm|vm-test|vm-wireless-test|vm-material|vm-stock|vm-stock-test|vm-native|vm-native-test|vm-bench|vm-render-bench|vm-native-bench]" >&2;exit 2;fi
goal=${1:-receiver}
case "$goal" in
    receiver|receiver-native|receiver-image|release|firmware|compression|startup|ui|apps|kernel|linux-lts|linux-lts-test|test|lint|replay|assemble|vm|vm-test|vm-wireless-test|vm-material|vm-stock|vm-stock-test|vm-native|vm-native-test|vm-bench|vm-render-bench|vm-native-bench) ;;
    *) echo "Unknown build goal: $goal" >&2;exit 2;;
esac
if [[ "$goal" == receiver-image && -z ${AVH_BOARD:-} ]];then
    goal=receiver-native
fi
export JOBS=${JOBS:-$(nproc)}
[[ "$JOBS" =~ ^[1-9][0-9]*$ ]] || { echo 'JOBS must be a positive integer.' >&2;exit 2; }
if [[ -n ${AVH_CACHE:-} ]];then
    AVH_CACHE=$(realpath -e "$AVH_CACHE")
    export AVH_CACHE
fi
unset CARGO_TARGET_DIR CARGO_BUILD_TARGET CARGO_BUILD_JOBS MAKEFLAGS MFLAGS CARGO_MAKEFLAGS
# With only one slot make has no jobserver descriptors to pass to Cargo.
if [[ "$JOBS" == 1 ]];then export CARGO_BUILD_JOBS=1;fi
mkdir -p out
exec 9>out/.build.lock
flock -n 9 || { echo 'This tree already has an active build.' >&2;exit 1; }
case "$goal" in
    linux-lts) exec drivers/lts/build.sh ;;
    linux-lts-test) exec drivers/lts/run.sh ;;
esac
if [[ -d offline ]];then
    echo 'Checking the local dependency bundle with network fallback disabled.'
    (cd offline && sha256sum --quiet --check SHA256SUMS)
    export CARGO_HOME="$PWD/out/offline-cargo" CARGO_NET_OFFLINE=true
    export AVH_CACHE="$PWD/offline/cache" AVH_STRICT_OFFLINE=1
    mkdir -p "$CARGO_HOME"
    {
        echo '[source.crates-io]'
        echo 'replace-with = "local"'
        echo '[source.local]'
        printf 'directory = %s\n' "$(jq -n --arg d "$PWD/offline/vendor" '$d')"
        echo '[net]'
        echo 'offline = true'
    } > "$CARGO_HOME/config.toml"
fi
# Strip absolute host paths from compiler diagnostics embedded in binaries.
# The unit separator keeps a project path with spaces a single rustc argument.
if [[ -z ${CARGO_ENCODED_RUSTFLAGS:-} && -z ${RUSTFLAGS:-} ]];then
    remaps=("--remap-path-prefix=$(rustc --print sysroot)=/rust" "--remap-path-prefix=$PWD=/avh")
    registry=$(realpath -m "${CARGO_HOME:-$HOME/.cargo}/registry/src")
    # With an empty Cargo home the registry directory does not exist yet.
    # Resolve the shared libc dependency using the small codec lockfile so
    # rustc can strip host paths even on the very first compilation.
    if [[ $goal != kernel && ! -d offline/vendor ]] && ! compgen -G "$registry/index.crates.io-*" >/dev/null;then
        cargo fetch --locked --manifest-path third_party/livi/Cargo.toml
    fi
    for path in "$registry"/* "$PWD/offline/vendor";do
        [[ ! -d "$path" ]] || remaps+=("--remap-path-prefix=$path=/crates")
    done
    CARGO_ENCODED_RUSTFLAGS=$(IFS=$'\037';echo "${remaps[*]}")
    export CARGO_ENCODED_RUSTFLAGS
fi
if [[ "$goal" == release || "$goal" == receiver* || "$goal" == vm* ]];then
    tools/source.sh --digest > out/source-before.sha256
fi
if [[ "$goal" == receiver* || "$goal" == vm* ]];then
    AVH_HOME_SOURCE=$(cat out/source-before.sha256)
    export AVH_HOME_SOURCE
fi
echo "AVH-Z5190BT 8.11 • $goal • $JOBS parallel jobs • experimental, no device writes"
exec make --no-print-directory --output-sync=target --jobs="$JOBS" -f tools/build.mk "$goal"
