#!/usr/bin/env bash
# Same initramfs, stock C runtime, DSP and Rust codec on each ARM kernel.
# Accept one kernel for smoke tests or a matched pair for comparisons.
set -euo pipefail
export LC_ALL=C
umask 022
cd "$(dirname "$0")/.."
if (( $# < 1 || $# > 2 )); then
    echo "Usage: $0 KERNEL_DIR [KERNEL_DIR]" >&2
    exit 2
fi
# The stock Gerda tree exposes just one application CPU. Preserve both
# hardware cores in the machine and choose how many Linux may bring up.
cores=${AVH_BENCH_CPUS:-2}
[[ $cores == 1 || $cores == 2 ]] || { echo 'AVH_BENCH_CPUS must be 1 or 2' >&2; exit 2; }
pairs=${AVH_RUNS:-1}
[[ "$pairs" =~ ^[1-9][0-9]?$ ]] || { echo 'AVH_RUNS must be 1..99' >&2; exit 2; }
loops=${AVH_STREAM_LOOPS:-0}
[[ "$loops" =~ ^([0-9]|1[0-9]|2[0-4])$ ]] || { echo 'AVH_STREAM_LOOPS must be 0..24' >&2; exit 2; }
kernels=("$@")
format=${AVH_KERNEL_FORMAT:-packed}
case "$format" in
    packed|vm) ;;
    *) echo 'AVH_KERNEL_FORMAT must be packed or vm' >&2; exit 2 ;;
esac
kernel_image() {
    if [[ $format == vm && -f "$1/vexpress.uImage" ]]; then
        printf '%s/vexpress.uImage\n' "$1"
    else
        printf '%s/zImage\n' "$1"
    fi
}
for kernel in "${kernels[@]}"; do
    for name in zImage vexpress-v2p-ca9.dtb; do
        [[ -s $kernel/$name ]] || { echo "Missing $kernel/$name" >&2; exit 2; }
    done
done
mkdir -p out
results=$(mktemp -d out/kernel-compare.XXXXXXXX)
echo "Results in $results"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
target=${CARGO_TARGET_DIR:-target}
rust_target=armv7-unknown-linux-musleabihf
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER=${CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER:-rust-lld}
cargo build --locked -p avh-audio --features airplay
cargo build --locked -p avh-audio --features airplay --release --target "$rust_target"
bin="$target/$rust_target/release/avh-audio"
tools/test-airplay.sh "$target/debug/avh-audio" "$work/data"
root=$work/root
avh=firmware/CVJ2791-G.avh
echo "f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269  $avh" | sha256sum -c -
export PATH="$PWD/tools/bin:$PWD/tools/qemu:$PATH"
unsquashfs -no-progress -processors 2 -o $((0x225f400)) -d "$root" "$avh" \
    bin/busybox lib/{ld,libc,libm}-2.19-2014.04.so
ln -s busybox "$root/bin/sh"
ln -s libc-2.19-2014.04.so "$root/lib/libc.so.6"
ln -s libm-2.19-2014.04.so "$root/lib/libm.so.6"
ln -s ld-2.19-2014.04.so "$root/lib/ld-linux-armhf.so.3"
mkdir -p "$root"/{tmp,dev,proc}
cp fixtures/avh-settings.json "$root/config.json"
install -m755 "$bin" "$root/avh-audio"
build_guest_program() {
    local output=$1
    shift
    clang --target=armv7a-linux-gnueabihf -march=armv7-a -mfpu=vfpv3-d16 -mfloat-abi=hard \
    -mno-unaligned-access -fno-math-errno -O3 -std=c11 -fPIC -Wall -Wextra -Werror \
    -nostdlib -fuse-ld=lld -Wl,--dynamic-linker=/lib/ld-linux-armhf.so.3 \
    -Wl,-T,linux-dap/avh_arm_glibc219.ld -Wl,--hash-style=both -Wl,-z,max-page-size=0x1000 \
    -Ilinux-dap linux-dap/avh_arm_crt.S "$@" \
    "$root/lib/libm.so.6" "$root/lib/libc.so.6" "$root/lib/ld-linux-armhf.so.3" -o "$root/$output"
}
build_guest_program bench tools/kernel-workload.c linux-dap/avh_dap_dsp.c
# Repeat complete, framed inputs. The guest checks decoded sample counts.
for fmt in alac24 aac-lc; do
    count=560
    if [[ $fmt == aac-lc ]]; then count=48; fi
    files=()
    for ((i=0; i<count; i++)); do files+=("$work/data/$fmt.48000"); done
    cat "${files[@]}" > "$root/$fmt"
    # AAC encoders may emit a different number of priming frames.
    "$target/debug/avh-audio" airplay fixtures/avh-settings.json "$fmt" 48000 stereo \
        < "$root/$fmt" | wc -c > "$root/$fmt.bytes"
    test "$(cat "$root/$fmt.bytes")" -gt 0
done
cat > "$root/init" <<'GUEST'
#!/bin/sh
export PATH=/bin
set -eu
busybox mount -t devtmpfs devtmpfs /dev
exec </dev/console >/dev/console 2>&1
trap 'echo BENCH-FAIL; busybox poweroff -f' EXIT
busybox mount -t proc proc /proc
echo BENCH-READY
echo online_cpus "$(busybox grep -c '^processor[[:space:]]*:' /proc/cpuinfo)"
echo kernel "$(busybox uname -r)"
busybox grep -E '^(MemTotal|MemFree|Cached):' /proc/meminfo
cd /
/bench
for fmt in alac24 aac-lc; do
    /bench "$fmt"
    expect=$(busybox cat "/$fmt.bytes")
    [ "$(busybox wc -c </tmp/music)" -eq "$expect" ]
    echo "PCM $fmt $expect $(busybox md5sum /tmp/music)"
    /bench "$fmt" stereo24
    [ "$(busybox wc -c </tmp/music24)" -eq "$((expect * 2))" ]
    echo "PCM ${fmt}_wide $((expect * 2)) $(busybox md5sum /tmp/music24)"
done
GUEST
# Keep the optional paced test and its executable out of the short benchmark.
if ((loops)); then
    build_guest_program stream-sink tools/stream-sink.c
    echo "loops=$loops" >>"$root/init"
    cat >>"$root/init" <<'GUEST'
for fmt in alac24 aac-lc; do
    echo "stream_codec $fmt"
    # A finite file keeps the producer out of the timed section. The
    # decoder runs once for the whole track, with a bounded pipe to the sink.
    i=0
    : >/tmp/track
    while [ "$i" -lt "$loops" ]; do
        busybox cat "/$fmt" >>/tmp/track
        i=$((i+1))
    done
    ( /avh-audio airplay /config.json "$fmt" 48000 stereo24 </tmp/track &&
      echo ok >"/tmp/$fmt.ok" ) | /stream-sink >/tmp/metrics
    [ "$(busybox cat "/tmp/$fmt.ok")" = ok ]
    busybox cat /tmp/metrics
    # The S16 reference counted four bytes per stereo frame.
    expected=$(busybox cat "/$fmt.bytes")
    [ "$(busybox awk '/^stream_audio / {print $2}' /tmp/metrics)" -eq "$((expected * loops / 4))" ]
done
GUEST
    echo 'run,kernel,codec,frames,periods,lag_p50_us,lag_p99_us,max_us,over5ms,over20ms' >"$results/streams.csv"
fi
cat >>"$root/init" <<'GUEST'
echo BENCH-PASS
trap - EXIT
busybox poweroff -f
GUEST
chmod +x "$root/init"
# Stabilize the guest hash between invocations too. Work directories, host
# inodes, symlink times and find's traversal order are not test inputs.
(
    cd "$root"
    find . -exec touch -h -d @0 {} +
    find . -print0 | sort -z | cpio --reproducible --null -o -H newc --owner 0:0 --quiet
) | gzip -n -1 > "$work/guest.gz"
{
    LD_LIBRARY_PATH="$PWD/tools/qemu/lib" qemu-system-arm --version
    printf 'machine=vexpress-a9 cpu=cortex-a9 cores=%s memory=256MiB pairs=%s\n' "$cores" "$pairs"
    grep -m1 '^model name' /proc/cpuinfo || true
    grep '^Cpus_allowed_list:' /proc/self/status || true
    rustc --version
    clang --version | head -1
    sha256sum tools/kernel-workload.c tools/compare-kernels.sh fixtures/avh-settings.json
    if ((loops)); then
        echo "stream_loops=$loops"
        sha256sum tools/stream-sink.c
        (cd "$work"; sha256sum root/stream-sink)
    fi
    sha256sum "$bin"
    (cd "$work"; sha256sum root/bench guest.gz root/{alac24,aac-lc})
    echo "kernel_format=$format"
    for kernel in "${kernels[@]}"; do sha256sum "$(kernel_image "$kernel")" "$kernel/vexpress-v2p-ca9.dtb"; done
} > "$results/inputs.txt"
echo 'run,kernel,boot_ms,free_kib,ipc_p50_us,ipc_p95_us,ipc_p99_us,ipc_max_us,dsp_p50_us,dsp_p95_us,dsp_p99_us,dsp_max_us,late_blocks,blocks,alac24_ms,aac_lc_ms,alac24_wide_ms,aac_lc_wide_ms' > "$results/times.csv"
run_vm() {
    local kernel=$1 log=$2 i=$3
    local start=$EPOCHREALTIME
    LD_LIBRARY_PATH="$PWD/tools/qemu/lib" timeout "$((90 + 12 * loops))" qemu-system-arm \
        -M vexpress-a9 -cpu cortex-a9 -smp 2 -m 256M \
        -display none -serial stdio -monitor none -nic none -no-reboot -audio none \
        -kernel "$(kernel_image "$kernel")" -dtb "$kernel/vexpress-v2p-ca9.dtb" -initrd "$work/guest.gz" \
        -append "console=ttyAMA0 loglevel=4 maxcpus=$cores rdinit=/init LD_LIBRARY_PATH=/lib panic=1" \
        </dev/null 2>&1 | stdbuf -oL tr -d '\r\000' | while IFS= read -r line; do
            if [[ $line == BENCH-READY ]]; then
                echo "boot_time $start $EPOCHREALTIME"
            fi
            printf '%s\n' "$line"
        done | tee "$log"
    grep -Fxq BENCH-PASS "$log"
    grep -Fxq "online_cpus $cores" "$log"
    if grep -Eq 'BENCH-FAIL|Kernel panic|Oops:|BUG:|WARNING: CPU:' "$log"; then return 1; fi
    grep '^PCM ' "$log" > "$log.pcm"
    [[ $(wc -l < "$log.pcm") == 5 ]]
    if ((loops)); then
        grep '^stream_audio ' "$log" >>"$log.pcm"
        awk -v run="$i" '
            $1=="kernel" {kernel=$2}
            $1=="stream_codec" {fmt=$2}
            $1=="stream_periods" {n=$2; lo=$4; hi=$6; worst=$8; slow=$10; empty=$12}
            $1=="stream_audio" {
                if (!kernel || ++seen[fmt]!=1 || $2<=0 || n!=int(($2+239)/240)-4 ||
                    hi<lo || worst<hi || n<slow || slow<empty) exit 1
                print run","kernel","fmt","$2","n","lo","hi","worst","slow","empty
                n=0
            }
            END { if (!seen["alac24"] || !seen["aac-lc"]) exit 1 }
        ' "$log" >"$log.streams"
    fi
    awk -v n="$i" '
        $1=="boot_time" {boot=sprintf("%.3f",1000*($3-$2))}
        $1=="kernel" {kernel=$2}
        $1=="MemFree:" {mem=$2}
        $1=="ipc_us" {ipc=$2","$3","$4","$5}
        $1=="dsp_us" {dsp=$2","$3","$4","$5}
        $1=="dsp_late" {late=$2","$3}
        $1=="alac24_ms" {alac=$2}
        $1=="aac-lc_ms" {aac=$2}
        $1=="alac24_wide_ms" {alac24=$2}
        $1=="aac-lc_wide_ms" {aac24=$2}
        END {
            if (!kernel || boot<=0 || !mem || !ipc || !dsp || !late || !alac || !aac || !alac24 || !aac24) exit 1
            if (split(late, values, ",") != 2 || values[2] != 1000 || values[1] !~ /^[0-9]+$/) exit 1
            print n","kernel","boot","mem","ipc","dsp","late","alac","aac","alac24","aac24
        }' "$log" > "$log.csv"
}
# Alternate launch order per pair. A trial owns its log and decoded data
# checks. Only the parent touches the common PCM reference and CSV files.
trial_kernel() {
    local index=$1 n=${#kernels[@]} i k
    i=$((1 + index/n))
    k=$(((index%n + i - 1) % n))
    run_vm "${kernels[k]}" "$results/$i-$k.log" "$i"
}
. tools/bench-jobs.sh
bench_pool "$results" "$((pairs * $#))" "$cores" Kernel trial_kernel
cp "$results/1-0.log.pcm" "$results/reference.txt"
for ((i=1; i<=pairs; i++)); do
    for ((j=0; j<$#; j++)); do
        k=$(((j + i - 1) % $#))
        log=$results/$i-$k.log
        diff -u "$results/reference.txt" "$log.pcm"
        cat "$log.csv" >> "$results/times.csv"
        if ((loops)); then cat "$log.streams" >> "$results/streams.csv"; fi
        rm -f "$log.pcm" "$log.csv" "$log.streams"
    done
done
if (( $# == 2 )) && grep -q ',3\.14\.19,' "$results/times.csv" && grep -q ',6\.18\.71-avh-lab,' "$results/times.csv"; then
    python3 tools/benchmark-report.py "$results" --kernels "$results"
fi
echo "Completed $pairs run(s) per kernel. See $results/times.csv"
