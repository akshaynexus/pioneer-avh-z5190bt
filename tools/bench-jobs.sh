# Shared by the benchmark scripts. Each trial writes to its own directory or
# log. The parent verifies and merges them in trial order after all workers exit.
. drivers/lts/jobs.sh

bench_workers() {
    local threads budget limit
    threads=$(nproc)
    budget=${JOBS:-$threads}
    limit=${AVH_BENCH_WORKERS:-$threads}
    [[ $budget =~ ^[1-9][0-9]*$ && $limit =~ ^[1-9][0-9]*$ ]] || {
        echo 'JOBS and AVH_BENCH_WORKERS must be positive integers.' >&2
        return 2
    }
    if ((budget > threads)); then budget=$threads; fi
    budget=$((budget / $1))
    if ((budget < 1)); then budget=1; fi
    if ((budget > limit)); then budget=$limit; fi
    echo "$budget"
}

# Keep concurrent emulator instances on separate cores where possible. Read
# Linux's allowed affinity first, including taskset and cpuset restrictions.
# Group SMT siblings together so two busy guests do not share a physical
# core on one socket while another socket sits idle.
bench_masks() {
    local workers=$1
    case ${AVH_BENCH_PIN:-auto} in
        0) return 0 ;;
        auto) command -v taskset >/dev/null && command -v python3 >/dev/null || return 0 ;;
        1) command -v taskset >/dev/null || return 1 ;;
        *) echo 'AVH_BENCH_PIN must be auto, 0 or 1' >&2; return 2 ;;
    esac
    python3 - "$workers" "${JOBS:-$(nproc)}" <<'PY'
import os
from pathlib import Path
import sys
n, budget = map(int, sys.argv[1:])
cpus = sorted(os.sched_getaffinity(0))
cores = {}
for cpu in cpus:
    try:
        siblings = Path(f"/sys/devices/system/cpu/cpu{cpu}/topology/thread_siblings_list").read_text().strip()
    except OSError:
        siblings = str(cpu)
    cores.setdefault(siblings, []).append(cpu)
# If the user caps JOBS, use distinct cores before adding SMT threads.
order = [cpu for column in range(max(map(len, cores.values()))) for group in cores.values() for cpu in group[column:column + 1]]
selected = set(order[:budget])
flat = [cpu for group in cores.values() for cpu in group if cpu in selected]
if n > len(flat):
    raise SystemExit("Not enough allowed CPUs for the worker pool")
print(" ".join(",".join(map(str, flat[i*len(flat)//n:(i+1)*len(flat)//n])) for i in range(n)))
PY
}

# A single-byte token can be acquired atomically by independent queues.
bench_tokens=abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789
bench_shared() {
    local workers=$1
    AVH_BENCH_MASKS=
    if [[ -z ${AVH_KERNEL_CPUS:-}${AVH_PANEL_CPUS:-} ]] && ((workers <= ${#bench_tokens})); then
        AVH_BENCH_MASKS=$(bench_masks "$workers")
    fi
    export AVH_BENCH_MASKS
    if [[ -n $AVH_BENCH_MASKS ]]; then
        printf '%s' "${bench_tokens:0:workers}" >&"$AVH_BENCH_FD"
    else
        printf '%*s' "$workers" '' | tr ' ' . >&"$AVH_BENCH_FD"
    fi
}

# bench_pool DEST TOTAL HOST_THREADS_PER_TRIAL LABEL CALLBACK
# CALLBACK receives a zero-based trial index. Run in a subshell to preserve
# the caller's EXIT trap and any sibling jobs launched by the build system.
bench_pool() (
    set -euo pipefail
    local dest=$1 total=$2 cost=$3 label=$4 callback=$5
    local workers next=0 done_count=0 pid rc i slot token prefix masks
    local -a groups=()
    local -A active=() occupied=() assignments=()
    workers=$(bench_workers "$cost")
    if ((workers > total)); then workers=$total; fi
    echo "$label: $workers workers for $total runs"
    printf 'workers=%s host_threads_per_trial=%s\n' "$workers" "$cost" >> "$dest/inputs.txt"
    if [[ -n ${AVH_BENCH_FD:-} ]]; then
        masks=${AVH_BENCH_MASKS:-}
    else
        masks=$(bench_masks "$workers")
    fi
    read -r -a groups <<<"$masks"
    printf 'affinity=%s\n' "${masks:-inherited}" >>"$dest/inputs.txt"
    trap 'exit 130' INT TERM HUP
    trap 'avh_pids=("${!active[@]}"); avh_stop; wait || :' EXIT
    while ((done_count < total)); do
        while ((next < total && ${#active[@]} < workers)); do
            slot=0
            while [[ -n ${occupied[$slot]:-} ]]; do slot=$((slot + 1)); done
            (
                # all-compare shares one slot per two-vCPU guest across all
                # queues. Return the exact same slot, including on failure.
                if [[ -n ${AVH_BENCH_FD:-} ]]; then
                    read -r -N 1 -u "$AVH_BENCH_FD" token
                    trap 'printf "%s" "$token" >&"$AVH_BENCH_FD"' EXIT
                    if [[ -n $masks ]]; then
                        prefix=${bench_tokens%%"$token"*}
                        slot=${#prefix}
                    fi
                fi
                if [[ -n $masks ]]; then
                    taskset -pc "${groups[$slot]}" "$BASHPID" >/dev/null
                    printf '%s %s\n' "$next" "${groups[$slot]}" >>"$dest/affinity.txt"
                fi
                "$callback" "$next"
            ) > "$dest/worker-$next.log" 2>&1 &
            active[$!]=$next
            occupied[$slot]=1
            assignments[$!]=$slot
            next=$((next + 1))
        done
        rc=0
        if ((BASH_VERSINFO[0] > 5 || (BASH_VERSINFO[0] == 5 && BASH_VERSINFO[1] >= 1))); then
            wait -n -p pid "${!active[@]}" || rc=$?
        else
            for pid in "${!active[@]}"; do break; done
            wait "$pid" || rc=$?
        fi
        i=${active[$pid]}
        unset 'occupied[${assignments[$pid]}]' 'assignments[$pid]'
        unset 'active[$pid]'
        if ((rc != 0)); then
            echo "$label trial $((i+1)) failed. See $dest/worker-$i.log" >&2
            tail -35 "$dest/worker-$i.log" >&2
            exit "$rc"
        fi
        rm -f "$dest/worker-$i.log"
        done_count=$((done_count + 1))
        echo "AVH-STEP $done_count/$total $label completed $done_count of $total"
    done
)
