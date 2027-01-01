#!/usr/bin/env bash
# Receiver application and offline lab. No mounted volumes, USB or flash writes.
set -euo pipefail
cd "$(dirname "$0")"
source tools/host-env.sh
if [[ $# -gt 1 ]];then echo "Usage: $0 [receiver|receiver-native|receiver-image|release|firmware|compression|startup|ui|apps|kernel|linux-3|linux-3-test|linux-6|linux-6-test|linux-6-gerda-test|linux-compare|all-compare|linux-lts|linux-lts-test|test|lint|replay|assemble|vm|vm-test|vm-wireless-test|vm-wireless-6-test|vm-wireless-gerda-6-test|vm-wireless-compare|vm-linux-3|vm-linux-3-test|vm-linux-6|vm-linux-6-test|vm-gerda-6|vm-gerda-6-test|vm-gerda-6-bench|vm-linux-compare|vm-material|vm-stock|vm-stock-test|vm-native|vm-native-test|vm-bench|vm-render-bench|vm-native-bench]" >&2;exit 2;fi
goal=${1:-receiver}
case "$goal" in
    receiver|receiver-native|receiver-image|release|firmware|compression|startup|ui|apps|kernel|linux-3|linux-3-test|linux-6|linux-6-test|linux-6-gerda-test|linux-compare|all-compare|linux-lts|linux-lts-test|test|lint|replay|assemble|vm|vm-test|vm-wireless-test|vm-wireless-6-test|vm-wireless-gerda-6-test|vm-wireless-compare|vm-linux-3|vm-linux-3-test|vm-linux-6|vm-linux-6-test|vm-gerda-6|vm-gerda-6-test|vm-gerda-6-bench|vm-linux-compare|vm-material|vm-stock|vm-stock-test|vm-native|vm-native-test|vm-bench|vm-render-bench|vm-native-bench) ;;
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
# Long builds report progress to AK Code when it offers an endpoint. The
# wrapper reruns this script, so output and exit status stay the same.
if [[ -z ${AVH_PROGRESS_ACTIVE:-} && ! -d offline && ${AKCODE_PROGRESS:-1} != 0 &&
      -n ${T3CODE_PROGRESS_URL:-}${AKCODE_PROGRESS_URL:-}${AKCODE_PROGRESS_REMOTE_URL:-} ]];then
    case "$goal" in
        receiver*|release|firmware|kernel|linux-*|test|lint|*-test|*-compare|*-bench|startup)
            if cargo build --quiet --locked --release -p avh-progress;then
                exec target/release/avh-progress "$goal" -- "$PWD/build.sh" "$goal"
            fi
            echo 'Progress reporting is unavailable. Building without it.' >&2 ;;
    esac
fi
mkdir -p out
exec 9>out/.build.lock
flock -n 9 || { echo 'This tree already has an active build.' >&2;exit 1; }
case "$goal" in
    linux-3) goal=kernel ;;
    linux-6-gerda-test) exec drivers/lts/run.sh out/lts --gerda ;;
    linux-6-test|linux-lts-test) exec drivers/lts/run.sh ;;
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
        rev=$(sed -n 's/^akcode-progress = .*rev = "\([0-9a-f]*\)".*/\1/p' progress/Cargo.toml)
        printf '[source."git+https://github.com/akshaynexus/akcode-progress?rev=%s"]\n' "$rev"
        echo 'git = "https://github.com/akshaynexus/akcode-progress"'
        printf 'rev = "%s"\n' "$rev"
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
case "$goal" in
    linux-6|linux-lts)
        # A clean LTS build must also work without a prior 3.14 VM run.
        if [[ $(uname -s) == Linux && $(uname -m) == x86_64 ]]; then
            if [[ ! -e firmware/CVJ2791-G.avh ]]; then tools/get-firmware.sh; fi
            if [[ ! -x tools/bin/unsquashfs || ! -x tools/qemu/qemu-system-arm ||
                  ! -r tools/lib/libunicorn.so ]]; then
                tools/get-tools.sh
            fi
        fi
        exec drivers/lts/build.sh ;;
esac
if [[ "$goal" == release || "$goal" == receiver* || "$goal" == vm* || "$goal" == all-compare ]];then
    tools/source.sh --digest > out/source-before.sha256
fi
if [[ "$goal" == receiver* || "$goal" == vm* || "$goal" == all-compare ]];then
    AVH_HOME_SOURCE=$(cat out/source-before.sha256)
    export AVH_HOME_SOURCE
fi
echo "AVH-Z5190BT 8.11 • $goal • $JOBS parallel jobs • experimental, no device writes"
# Allow benchmark completion markers through immediately, including for
# non-recursive recipes. Trial output is already isolated by the runner.
sync=target
case "$goal" in *-compare|*-bench|startup) sync=none ;; esac
exec make --no-print-directory --output-sync="$sync" --jobs="$JOBS" -f tools/build.mk "$goal"
