#!/usr/bin/env bash
# Run after vm-root and make-bench.sh, normally via ./build.sh vm-linux-compare.
# Compare one unmodified runtime on both reference kernels. No USB artifacts.
set -euo pipefail
export LC_ALL=C
# Keep the matched comparison separate from single-core and stress tests.
unset AVH_PANEL_GERDA AVH_PANEL_RETAIN AVH_PANEL_PROFILE
export AVH_PANEL_PACE=1
cd "$(dirname "$0")/.."
. tools/bench-jobs.sh
if [[ $# == 1 && $1 == --gerda ]]; then
    export AVH_PANEL_GERDA=1 AVH_LTS_INIT=native
    export AVH_PANEL_MOVES=${AVH_PANEL_MOVES:-720}
    cpus=1
    passes=1
    prefix=gerda-compare
    first=6
else
    [[ $# == 0 ]] || { echo 'Expected compare-panels.sh [--gerda]' >&2; exit 2; }
    export AVH_PANEL_MOVES=${AVH_PANEL_MOVES:-72}
    cpus=2
    passes=2
    prefix=panel-compare
    first=3
fi
# Both machine models run with two QEMU CPUs. The Gerda guest uses only
# CPU 1, with the other core parked and a host I/O thread driving the VM.
[[ $AVH_PANEL_MOVES == 72 || $AVH_PANEL_MOVES == 720 ]] || { echo 'AVH_PANEL_MOVES must be 72 or 720' >&2; exit 2; }
workers=$(bench_workers 2)
rounds=$(((workers + passes - 1) / passes))
pairs=${AVH_RUNS:-$((rounds > 99 ? 99 : rounds))}
[[ $pairs =~ ^[1-9][0-9]?$ ]] || { echo 'AVH_RUNS must be 1..99' >&2; exit 2; }
dest=$(mktemp -d "out/$prefix.XXXXXXXX")
echo "Results in $dest"
export AVH_LTS_DIR=${AVH_LTS_DIR:-out/lts}
if [[ $cpus == 1 ]]; then
    printf 'runs=%s\nboard=gerda-cpu1 cores=1 ram=156MiB nohz=off highres=off\nlinux_6_live_init=native\nlinux_6_live_storage=nor\n' "$pairs" >"$dest/inputs.txt"
    boot_inputs=("$AVH_LTS_DIR"/{zImage,board/gerda-vm.dtb,panel.cpio.gz} drivers/lts/board/vm.sh)
else
    printf 'pairs=%s\nboard=vexpress-a9 cores=2 ram=256MiB nohz=off highres=off\n' "$pairs" >"$dest/inputs.txt"
    export AVH_LTS_INIT=${AVH_LTS_INIT:-native}
    [[ $AVH_LTS_INIT == native || $AVH_LTS_INIT == stock ]] || exit 2
    export AVH_LTS_STORAGE=${AVH_LTS_STORAGE:-virtio}
    if [[ $AVH_LTS_INIT == stock ]]; then AVH_LTS_STORAGE=mmc; fi
    [[ $AVH_LTS_STORAGE == virtio || $AVH_LTS_STORAGE == mmc ]] || exit 2
    printf 'linux_6_live_init=%s\nlinux_3_storage=mmc\nlinux_6_live_storage=%s\n' \
        "$AVH_LTS_INIT" "$AVH_LTS_STORAGE" >>"$dest/inputs.txt"
    boot_inputs=(out/vm/{zImage,vexpress-v2p-ca9.dtb} "$AVH_LTS_DIR"/{zImage,vexpress-v2p-ca9.dtb,vexpress.uImage,panel.cpio.gz})
fi
printf 'framebuffer_moves=%s\nframebuffer_clock=highres-requested\npaced_moves=240\n' "$AVH_PANEL_MOVES" >>"$dest/inputs.txt"
sha256sum "${boot_inputs[@]}" out/vm/panel-init.cpio out/avh-runtime.squashfs target/release/avh-viewer \
    tools/{run-boot,boot-vm}.sh >"$dest/images.sha256"
trial_panel() {
    local index=$1 pair v release log transport
    pair=$((1 + index/passes))
    v=3
    if ((cpus == 1 || (index + pair) % 2 == 0)); then v=6; fi
    release=3.14.19
    if [[ $v == 6 ]]; then release=6.18.71-avh-lab; fi
    log="$dest/$pair-$v.log"
    sha256sum --quiet --check "$dest/images.sha256"
    AVH_BENCH_CAPTURE="$dest/$pair-$v" tools/run-boot.sh --linux-"$v" --self-test 2>&1 | tee "$log"
    # All three boots must identify the guest. The viewer test must
    # reach the same locations in the same order on every repetition.
    [[ $(grep -Fxc "AVH-PANEL kernel $release" "$log") == 3 ]]
    [[ $(grep -Fxc "AVH-PANEL cpus $cpus" "$log") == 3 ]]
    transport=socket
    if [[ $v == 6 ]]; then transport='sealed mapping'; fi
    [[ $(grep -Fxc "AVH-VIDEO $transport" "$log") -ge 2 ]]
    if grep -F 'AVH-VIDEO ' "$log" | grep -Fvx "AVH-VIDEO $transport"; then
        echo 'Unexpected compositor transport' >&2
        exit 1
    fi
    [[ $(wc -l <"$dest/$pair-$v/frames.sha256") == 14 ]]
}
bench_pool "$dest" "$((pairs * passes))" 2 Panel trial_panel
cp "$dest/1-$first/frames.sha256" "$dest/frames.sha256"
for ((pair=1; pair<=pairs; pair++)); do
    order=(6)
    if [[ $cpus == 2 ]]; then order+=(3); fi
    for v in "${order[@]}"; do
        diff -u "$dest/frames.sha256" "$dest/$pair-$v/frames.sha256"
    done
done
sha256sum --quiet --check "$dest/images.sha256"
python3 tools/benchmark-report.py "$dest" --pairs "$pairs" --moves "$AVH_PANEL_MOVES" --paced --paint "$@"
cat "$dest/times.csv"
echo "Matched kernel, 24 evdev and 62 viewer taps, $AVH_PANEL_MOVES unpaced and 240 paced framebuffer moves, 72 viewer moves and 14 captured screens per run."
