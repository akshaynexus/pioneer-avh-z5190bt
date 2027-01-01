#!/usr/bin/env bash
# Called by pioneer after staging and hashing the common read-only image.
set -euo pipefail
cd "$(dirname "$0")/.."
. tools/bench-jobs.sh

# Each boot has its own disk, network and log. Reject duplicate log owners
# before starting any guests, including when this helper is invoked directly.
declare -A selected=()
trials=()
for board in "$@"; do
    case "$board" in
        legacy) trials+=(legacy) ;;
        lts|gerda) trials+=("$board" "$board-media") ;;
        *) echo "Unknown wireless guest: $board" >&2; exit 2 ;;
    esac
    [[ ! ${selected[$board]+set} ]] || { echo "Duplicate wireless guest: $board" >&2; exit 2; }
    selected[$board]=1
done
((${#trials[@]})) || exit 2

trial_wireless() {
    local trial=${trials[$1]}
    local args=()
    case "$trial" in
        legacy) ;;
        *-media) args+=(--wireless-projection-lts) ;;
        *) args+=(--wireless-lts) ;;
    esac
    if [[ $trial == gerda* ]]; then args+=(--gerda); fi
    bash tools/boot-vm.sh "${args[@]}" || {
        echo "Wireless guest $trial failed. See out/vm/ for the serial log." >&2
        return 1
    }
}
mkdir -p out
work=$(mktemp -d out/wireless-compare.XXXXXXXX)
bench_pool "$work" "${#trials[@]}" 2 Wireless trial_wireless
# Keep the pool's failure output on error. Successful serial logs live in out/vm.
rm -rf -- "$work"
