# Run independent build and test steps together. Source this with avh_logs set
# to a private directory. Each step keeps its own log, printed when it ends so
# the output of one never lands inside another.
avh_pids=()
avh_names=()
avh_start() {
    local name=$1
    shift
    (
        SECONDS=0
        trap 'echo "AVH-TIME $name ${SECONDS}s"' EXIT
        "$@"
    ) >"${avh_logs:?}/$name.log" 2>&1 &
    avh_pids+=("$!")
    avh_names+=("$name")
}
avh_join() {
    local i failed=0
    for i in "${!avh_pids[@]}"; do
        if ! wait "${avh_pids[i]}"; then
            echo "Step ${avh_names[i]} failed" >&2
            failed=1
        fi
        cat "$avh_logs/${avh_names[i]}.log"
    done
    avh_pids=()
    avh_names=()
    return "$failed"
}
# Background jobs of a script ignore Ctrl-C, so end them explicitly.
avh_kill_tree() {
    local child
    for child in $(pgrep -P "$1" 2>/dev/null); do avh_kill_tree "$child"; done
    kill "$1" 2>/dev/null || :
}
avh_stop() {
    local pid
    for pid in "${avh_pids[@]}"; do avh_kill_tree "$pid"; done
}
