#!/usr/bin/env bash
# Compare two sealed ARM controller applications with one renderer workload.
# No device access or kernel boot. Both applications must provide Material 07's
# frame and animation API. Telemetry and storage commands are never sent.
set -euo pipefail
if (( $# != 2 )); then
    echo "Usage: $0 before/material-home.o after/material-home.o" >&2
    exit 2
fi
objects=("$(realpath "$1")" "$(realpath "$2")")
rounds=${AVH_UI_PAIRS:-6}
[[ $rounds =~ ^([1-9]|[1-9][0-9])$ ]] || { echo 'Set AVH_UI_PAIRS to 1..99' >&2; exit 2; }
cd "$(dirname "$0")/.."
mkdir -p out
dir=$(mktemp -d out/ui-compare.XXXXXXXX)
echo "Renderer comparison logs in $dir"
export LC_ALL=C
cargo build --release --locked -p avh-panel --example compact_stress
runner=target/release/examples/compact_stress
clang --target=armv7a-none-eabi -std=c11 -marm -mfloat-abi=soft -mno-unaligned-access \
    -ffreestanding -fno-builtin -Werror -Wall -Wextra -O2 -c panel/tests/compact_harness.c -o "$dir/driver.o"
for i in 0 1; do
    ld.lld -m armelf -static -e _start --no-undefined --gc-sections \
        "$dir/driver.o" "${objects[i]}" -o "$dir/app-$i"
    sha256sum < "${objects[i]}" | awk -v i="$i" '{print $1, "object-" i}' >> "$dir/inputs.txt"
done
{
    qemu-arm --version | head -1
    sha256sum "$dir/driver.o" "$runner" "$dir/app-0" "$dir/app-1"
} >> "$dir/inputs.txt"
trial_ui() {
    local index=$1 n i
    n=$((index/2 + 1))
    i=$(((index + n - 1) % 2))
    "$runner" "$dir/app-$i" --render-bench | tee "$dir/$n-$i.log"
}
. tools/bench-jobs.sh
bench_pool "$dir" "$((rounds * 2))" 1 Renderer trial_ui
for ((n=1;n<=rounds;n++)); do
    for i in $(((n+1)%2)) $((n%2)); do
        echo "Round $n object-$i"
        cat "$dir/$n-$i.log"
    done
done
