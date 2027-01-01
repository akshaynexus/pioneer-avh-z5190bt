#!/usr/bin/env bash
# Every two-vCPU guest draws from the same host budget. Optional taskset
# masks still constrain either workload for dedicated timing experiments.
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

mkdir -p out
dest=$(mktemp -d out/all-compare.XXXXXXXX)
. tools/bench-jobs.sh
workers=$(bench_workers 2)
kernel_cpus=${AVH_KERNEL_CPUS:-}
panel_cpus=${AVH_PANEL_CPUS:-}
printf 'kernel_pairs=%s cpus=%s\npanel_pairs=%s cpus=%s\nshared_workers=%s\n' \
    "$kernel_pairs" "${kernel_cpus:-inherited}" "$panel_pairs" "${panel_cpus:-inherited}" "$workers" | tee "$dest/inputs.txt"
echo "Combined logs in $dest"
# An unlinked FIFO keeps the budget private. As the shorter queues finish,
# longer queues can use all the slots without rebuilding their fixtures.
mkfifo "$dest/slots"
exec {AVH_BENCH_FD}<>"$dest/slots"
rm "$dest/slots"
export AVH_BENCH_FD
for ((i=0; i<workers; i++)); do printf . >&"$AVH_BENCH_FD"; done

trap 'avh_stop; exit 130' INT TERM HUP
AVH_RUNS=$kernel_pairs ${kernel_cpus:+taskset -c "$kernel_cpus"} \
    tools/compare-kernels.sh out/vm out/lts >"$dest/kernel.log" 2>&1 &
avh_pids+=("$!")
for setup in stock native gerda; do
    args=()
    if [[ $setup == gerda ]]; then args=(--gerda); fi
    AVH_LTS_INIT=$setup AVH_RUNS=$panel_pairs ${panel_cpus:+taskset -c "$panel_cpus"} \
        tools/compare-panels.sh "${args[@]}" >"$dest/panel-$setup.log" 2>&1 &
    avh_pids+=("$!")
done
total=$((kernel_pairs * 2 + panel_pairs * 5))
reported=0
report() {
    local kernel panel
    kernel=$(grep -c '^AVH-STEP ' "$dest/kernel.log" || :)
    panel=$(cat "$dest"/panel-{stock,native,gerda}.log | grep -c '^AVH-STEP ' || :)
    if ((kernel + panel > reported)); then
        reported=$((kernel + panel))
        echo "AVH-STEP $reported/$total Completed $kernel kernel and $panel panel runs"
    fi
}
# Live progress counts only verified trials. Each suite also checks its
# cross-run invariants before returning success.
logs=(kernel panel-stock panel-native panel-gerda)
for i in "${!avh_pids[@]}"; do
    pid=${avh_pids[i]}
    while kill -0 "$pid" 2>/dev/null; do
        report
        sleep 1
    done
    if ! wait "$pid"; then
        tail -35 "$dest/${logs[i]}.log" >&2
        unset 'avh_pids[i]'
        avh_stop
        exit 1
    fi
    unset 'avh_pids[i]'
done
report
((reported == total))
for log in "$dest"/*.log; do
    printf '%s %s\n' "${log##*/}" "$(sed -n 's/^Results in //p' "$log")"
done | tee "$dest/results.txt"
python3 tools/benchmark-report.py "$dest"
echo "All comparisons passed. See $dest"
