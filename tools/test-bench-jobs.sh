#!/usr/bin/env bash
# Deterministic pool checks without firmware, audio hardware or an emulator.
set -euo pipefail
cd "$(dirname "$0")/.."
. tools/bench-jobs.sh
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
unset AVH_BENCH_FD AVH_BENCH_WORKERS AVH_BENCH_MASKS AVH_BENCH_PIN AVH_PANEL_CPUS AVH_KERNEL_CPUS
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
if command -v taskset >/dev/null && (( $(nproc) >= 2 )); then
    mkdir "$work"/{d,e,f}
    AVH_BENCH_PIN=1
    JOBS=2
    bench_shared 2
    [[ $AVH_BENCH_MASKS =~ ^[0-9]+\ [0-9]+$ ]]
    affinity_trial() {
        local cpus
        cpus=$(awk '/Cpus_allowed_list/ {print $2}' "/proc/$BASHPID/status")
        [[ $cpus =~ ^[0-9]+$ && " $AVH_BENCH_MASKS " == *" $cpus "* ]]
        mkdir "$work/cpu-$cpus"
        sleep 0.02
        rmdir "$work/cpu-$cpus"
    }
    bench_pool "$work/d" 8 1 Panel affinity_trial >"$work/d/log" &
    a=$!
    bench_pool "$work/e" 8 1 Kernel affinity_trial >"$work/e/log" &
    b=$!
    wait "$a"
    wait "$b"
    read -t 2 -r -N 2 -u "$AVH_BENCH_FD" slots
    [[ $slots == ab || $slots == ba ]]
    unset AVH_BENCH_FD
    bench_pool "$work/f" 8 1 Independent affinity_trial >"$work/f/log"
    [[ $(wc -l <"$work/f/affinity.txt") == 8 ]]
    [[ $(AVH_BENCH_PIN=0 bench_masks 2) == "" ]]
    if AVH_BENCH_PIN=bad bench_masks 2 2>/dev/null; then exit 1; fi
fi
# The radio and projection boots must never take ownership of a sibling's
# serial log. Substitute a local argument recorder for the emulator.
unset AVH_BENCH_FD AVH_BENCH_MASKS AVH_BENCH_PIN
mkdir -p "$work"/{tools,drivers/lts}
cp tools/{bench-jobs,compare-wireless}.sh "$work/tools/"
cp drivers/lts/jobs.sh "$work/drivers/lts/"
cat >"$work/tools/boot-vm.sh" <<'BOOT'
echo "boot $*" >> calls
if [[ ${FAIL_MEDIA:-0} == 1 && $* == *projection* ]]; then exit 1; fi
BOOT
(
    cd "$work"
    bash tools/compare-wireless.sh legacy lts gerda >log
    grep -q '^AVH-STEP 5/5 Wireless' log
    printf 'boot %s\n' '' --wireless-lts '--wireless-lts --gerda' \
        --wireless-projection-lts '--wireless-projection-lts --gerda' | sort | cmp - <(sort calls)
    rm calls
    if bash tools/compare-wireless.sh lts lts 2>/dev/null; then exit 1; fi
    [[ ! -e calls ]]
    if FAIL_MEDIA=1 bash tools/compare-wireless.sh lts >log 2>&1; then exit 1; fi
    grep -q 'Wireless guest lts-media failed' log
)
echo 'Benchmark worker budget, shared slots, progress and failure handling passed.'
