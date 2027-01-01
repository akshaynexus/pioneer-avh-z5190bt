#!/usr/bin/env bash
# Full controller, including the stock display presenter and touch handling.
# Use only verified Material 07 packages with the original 8.11 Linux payload.
set -euo pipefail
export LC_ALL=C SDL_AUDIODRIVER=dummy
# Optional instruction and memory hooks distort the wall-clock samples and
# require each package's own symbol map. Run those separately.
unset AVH_VM_PROFILE AVH_VM_TIMELINE
if (( $# < 2 || $# > 8 )); then
    echo "Usage: $0 NATIVE_DIR NATIVE_DIR [NATIVE_DIR ...]" >&2
    exit 2
fi
rounds=${AVH_RUNS:-$#}
[[ $rounds =~ ^([1-9]|[1-9][0-9])$ ]] || { echo 'Set AVH_RUNS to 1..99' >&2; exit 2; }
packages=()
for dir in "$@"; do packages+=("$(realpath -e "$dir")"); done
cd "$(dirname "$0")/.."
mkdir -p out
result=$(mktemp -d out/controller-compare.XXXXXXXX)
echo "Controller logs in $result"
stock=firmware/CVJ2791-G.avh
name=CVJ2791-G.avh.candidate
echo "f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269  $stock" | sha256sum --quiet --check -
{
    printf 'packages=%s rounds=%s\n' "$#" "$rounds"
    grep -m1 '^model name' /proc/cpuinfo || true
    grep '^Cpus_allowed_list:' /proc/self/status || true
    sha256sum tools/{firmware-vm.c,firmware-vm.sh,vm-bench.h,vm-profile.h,compare-controller.sh}
} > "$result/inputs.txt"
states=()
hashes=()
for i in "${!packages[@]}"; do
    dir=${packages[i]}
    (cd "$dir" && sha256sum --quiet --check SHA256SUMS)
    state=$(jq -er '.application.symbols.state | select(type=="number")' "$dir/image.json")
    [[ $state =~ ^[0-9]+$ ]]
    expected=$(jq -er '.sha256' "$dir/image.json")
    [[ $expected =~ ^[0-9a-f]{64}$ ]]
    echo "$expected  $dir/$name" | sha256sum --quiet --check -
    cmp -i $((0x1f01a00)) "$dir/$name" "$stock"
    printf '%s  package-%s state=%s\n' "$expected" "$i" "$state" >> "$result/inputs.txt"
    states+=("$state")
    hashes+=("$expected")
done
# Rotate through each possible first package. Check the host runner stays
# identical across rounds. Compilation is outside the timing window.
runner=
for ((r=0; r<rounds; r++)); do
    for ((j=0; j<$#; j++)); do
        i=$(((r+j)%$#))
        image=${packages[i]}/$name
        echo "${hashes[i]}  $image" | sha256sum --quiet --check -
        log="$result/$((r+1))-$i.log"
        echo "AVH-STEP $((r*$#+j+1))/$((rounds*$#)) Round $((r+1)) package-$i"
        echo "Round $((r+1)) package-$i"
        timeout 180 tools/firmware-vm.sh --candidate "$image" "${states[i]}" --bench 2>&1 | tee "$log"
        grep -Fq "ARM UI with stock presenter" "$log"
        grep -Fq "Three EQ edits and 15 page transitions" "$log"
        grep -Fq "Every destination moved beyond its first visible frame" "$log"
        grep -Fq "EQ unique frames " "$log"
        grep -Fq "Guest time: EQ " "$log"
        current=$(sha256sum < out/stock/firmware-vm | cut -d' ' -f1)
        if [[ -z ${runner:-} ]]; then
            runner=$current
            printf '%s  controller-runner\n' "$runner" >> "$result/inputs.txt"
        fi
        [[ $current == "$runner" ]]
    done
done
echo "Completed $rounds run(s) per package. See $result."
