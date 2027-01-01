#!/usr/bin/env bash
# Deterministic pool checks without firmware, audio hardware or an emulator.
set -euo pipefail
cd "$(dirname "$0")/.."
. tools/bench-jobs.sh
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
unset AVH_BENCH_FD AVH_BENCH_WORKERS
JOBS=1
[[ $(bench_workers 2) == 1 ]]
JOBS=32
AVH_BENCH_WORKERS=1
[[ $(bench_workers 1) == 1 ]]
unset AVH_BENCH_WORKERS
if AVH_BENCH_WORKERS=0 bench_workers 1 2>/dev/null; then exit 1; fi

# Two separate queues share two slots. Entering a third overlapping trial
# must fail, and every successful callback must publish exactly one result.
mkdir "$work"/{a,b,c}
mkfifo "$work/slots"
exec {AVH_BENCH_FD}<>"$work/slots"
rm "$work/slots"
printf .. >&"$AVH_BENCH_FD"
check_trial() {
    local slot
    if mkdir "$work/slot1" 2>/dev/null; then slot=1
    else slot=2; mkdir "$work/slot2"; fi
    sleep 0.02
    mkdir "$dest/result-$1"
    rmdir "$work/slot$slot"
}
bench_pool "$work/a" 10 2 Kernel check_trial > "$work/a/log" &
a=$!
bench_pool "$work/b" 10 2 Panel check_trial > "$work/b/log" &
b=$!
wait "$a"
wait "$b"
for d in "$work/a" "$work/b"; do
    for i in {0..9}; do
        [[ -d "$d/result-$i" ]]
        grep -q "^AVH-STEP $((i+1))/10 " "$d/log"
    done
done
# A failed callback must stop before executing its next command. Its
# failure propagates to the caller and its output remains available.
bad_trial() {
    echo 'expected failure'
    false
    touch "$work/unreachable"
}
bench_pool "$work/c" 1 1 Error bad_trial > "$work/c/log" 2>&1 &
pid=$!
if wait "$pid"; then exit 1; fi
grep -q 'expected failure' "$work/c/worker-0.log"
[[ ! -e $work/unreachable ]]
read -t 2 -r -N 2 -u "$AVH_BENCH_FD" slots
[[ $slots == .. ]]
echo 'Benchmark worker budget, shared slots, progress and failure handling passed.'
