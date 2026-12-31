#!/usr/bin/env bash
# Both Linux comparisons at once, each on its own last-level cache so neither
# shares one with the other. Run through ./build.sh all-compare.
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
kernel_pairs=${AVH_RUNS:-24}
panel_pairs=${AVH_PANEL_RUNS:-3}
for count in "$kernel_pairs" "$panel_pairs"; do
    [[ $count =~ ^[1-9][0-9]?$ ]] || { echo 'AVH_RUNS and AVH_PANEL_RUNS must be 1..99' >&2; exit 2; }
done
# compare-kernels builds these again. Do it now so nothing compiles mid-run.
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER=${CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER:-rust-lld}
cargo build --locked -p avh-audio --features airplay
cargo build --locked -p avh-audio --features airplay --release --target armv7-unknown-linux-musleabihf

# The first two CPUs of a cache domain, such as "4-7,20-23" giving 4,5.
first_two() {
    local range=${1%%,*}
    local low=${range%-*} high=${range#*-}
    if ((high > low)); then echo "$low,$((low + 1))"; else echo "$low"; fi
}
mapfile -t domains < <(cat /sys/devices/system/cpu/cpu[0-9]*/cache/index3/shared_cpu_list 2>/dev/null | sort -t- -k1,1n -u)
kernel_cpus=${AVH_KERNEL_CPUS:-}
panel_cpus=${AVH_PANEL_CPUS:-}
# Leave the first domain to the rest of the machine when there are three.
if ((${#domains[@]} >= 3)); then
    kernel_cpus=${kernel_cpus:-$(first_two "${domains[1]}")}
    panel_cpus=${panel_cpus:-$(first_two "${domains[2]}")}
elif ((${#domains[@]} == 2)); then
    kernel_cpus=${kernel_cpus:-$(first_two "${domains[0]}")}
    panel_cpus=${panel_cpus:-$(first_two "${domains[1]}")}
fi

mkdir -p out
dest=$(mktemp -d out/all-compare.XXXXXXXX)
printf 'kernel_pairs=%s cpus=%s\npanel_pairs=%s cpus=%s\n' \
    "$kernel_pairs" "${kernel_cpus:-unpinned}" "$panel_pairs" "${panel_cpus:-unpinned}" | tee "$dest/inputs.txt"

kernel_lane() {
    AVH_RUNS=$kernel_pairs ${kernel_cpus:+taskset -c "$kernel_cpus"} tools/compare-kernels.sh out/vm out/lts
}
# Matched gives both kernels the factory init and emulated SD. Live is the
# interactive setup, where Linux 6 uses its own init and a virtio disk.
panel_lane() {
    local setup
    for setup in stock native; do
        AVH_LTS_INIT=$setup AVH_RUNS=$panel_pairs \
            ${panel_cpus:+taskset -c "$panel_cpus"} tools/compare-panels.sh >"$dest/panel-$setup.log" 2>&1
    done
}
. drivers/lts/jobs.sh
trap 'avh_stop; exit 130' INT TERM HUP
: >"$dest/kernel.log"
: >"$dest/panel-stock.log"
: >"$dest/panel-native.log"
kernel_lane >"$dest/kernel.log" 2>&1 &
kernel_pid=$!
avh_pids+=("$kernel_pid")
panel_pid=
if [[ -n $kernel_cpus && -n $panel_cpus ]]; then
    panel_lane &
    panel_pid=$!
    avh_pids+=("$panel_pid")
fi
total=$((kernel_pairs * 2 + panel_pairs * 4))
reported=0
report() {
    local kernel panel
    kernel=$(grep -c '^AVH-STEP ' "$dest/kernel.log" || :)
    panel=$(cat "$dest"/panel-{stock,native}.log | grep -c '^AVH-STEP ' || :)
    if ((kernel + panel > reported)); then
        reported=$((kernel + panel))
        echo "AVH-STEP $reported/$total Kernel run $kernel of $((kernel_pairs * 2)), panel boot $panel of $((panel_pairs * 4))"
    fi
}
watch() {
    while kill -0 "$1" 2>/dev/null; do
        report
        sleep 2
    done
}
failed=0
finish() {
    local pid=$1
    shift
    watch "$pid"
    if ! wait "$pid"; then
        failed=1
        tail -n 30 "$@" >&2
    fi
    report
}
finish "$kernel_pid" "$dest/kernel.log"
if [[ -z $panel_pid ]]; then
    # One cache domain: timing both at once would disturb each, so take turns.
    panel_lane &
    panel_pid=$!
    avh_pids+=("$panel_pid")
fi
finish "$panel_pid" "$dest"/panel-{stock,native}.log
((!failed)) || exit 1
for log in "$dest"/*.log; do
    printf '%s %s\n' "${log##*/}" "$(sed -n 's/^Results in //p' "$log")"
done | tee "$dest/results.txt"
echo "All comparisons passed. See $dest"
