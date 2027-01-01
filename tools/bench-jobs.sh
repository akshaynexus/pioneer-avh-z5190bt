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

# bench_pool DEST TOTAL HOST_THREADS_PER_TRIAL LABEL CALLBACK
# CALLBACK receives a zero-based trial index. Run in a subshell to preserve
# the caller's EXIT trap and any sibling jobs launched by the build system.
bench_pool() (
    set -euo pipefail
    local dest=$1 total=$2 cost=$3 label=$4 callback=$5
    local workers next=0 done_count=0 pid rc i
    local -A active=()
    workers=$(bench_workers "$cost")
    if ((workers > total)); then workers=$total; fi
    echo "$label: $workers workers for $total runs"
    printf 'workers=%s host_threads_per_trial=%s\n' "$workers" "$cost" >> "$dest/inputs.txt"
    trap 'exit 130' INT TERM HUP
    trap 'avh_pids=("${!active[@]}"); avh_stop; wait || :' EXIT
    while ((done_count < total)); do
        while ((next < total && ${#active[@]} < workers)); do
            (
                # all-compare shares one slot per two-vCPU guest across all
                # three queues. Only one byte is read or returned at a time.
                if [[ -n ${AVH_BENCH_FD:-} ]]; then
                    read -r -N 1 -u "$AVH_BENCH_FD" _
                    trap 'printf . >&"$AVH_BENCH_FD"' EXIT
                fi
                "$callback" "$next"
            ) > "$dest/worker-$next.log" 2>&1 &
            active[$!]=$next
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
