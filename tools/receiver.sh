#!/usr/bin/env bash
# Package exactly the object exercised below. The test caller and its Linux
# syscalls do not go into the application. No vendor input is required.
set -euo pipefail
cd "$(dirname "$0")/.."
export LC_ALL=C TZ=UTC
umask 022
ulimit -c 0
fail(){ echo "$*" >&2; exit 1; }
digest(){ sha256sum "$1" | cut -d' ' -f1; }
consistent(){
    [[ $AVH_HOME_SOURCE == "$(tools/source.sh --digest)" ]] ||
        fail "Source changed during the build. Rebuild before publishing."
}
[[ ${AVH_HOME_SOURCE:-} =~ ^[0-9a-f]{64}$ ]] || fail "Run ./build.sh receiver at the project root."
consistent
mkdir -p Builds
[[ ! -L Builds ]] || fail "Expected a local Builds folder."
scratch=$(mktemp -d "$PWD/Builds/.receiver.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT
kit="$scratch/kit"
mkdir -p "$kit"/{application,verification}
lib=target/armv7a-none-eabi/receiver/libavh_panel.a
obj="$kit/application/material-home.o"
roots=(material_{memory,heap_peak,abi,start,stop,resume,suspend,event,clock,media_key,display_report,projection,playback,cover,setting,status,blit,save,wallpaper,audio,audio_prepare,audio_stop,run,bt_art}
       material_native_{start,simd,cover,pixels,dirty,anim,sound,seed,stage,stage_seed,tone,tone_seed,display_report,volume,telemetry,log,action_take,dial_take,catalog,prefs,prefs_restore}
       avh_neon_{on,probe,span,lerp,blend} MATERIAL_SOURCE)
printf '%s\n' "${roots[@]}" | sort > "$scratch/exports"
ld.lld -m armelf -r --gc-sections --strip-debug "${roots[@]/#/-u}" "$lib" -o "$scratch/raw.o"
# Keep ARM relocations and the public API while making compiler-builtins
# local. This avoids exporting a second libc to a board link.
llvm-objcopy --strip-debug --strip-unneeded --remove-section=.llvmbc \
    --remove-section=.llvmcmd --remove-section=.comment --remove-section=.llvm_addrsig \
    --keep-global-symbols="$scratch/exports" --keep-symbols="$scratch/exports" \
    "$scratch/raw.o" "$obj"
llvm-nm -gP --defined-only "$obj" | awk '{print $1}' | sort > "$kit/verification/exports.txt"
diff -u "$scratch/exports" "$kit/verification/exports.txt"
llvm-nm --undefined-only "$obj" | awk '{print $NF}' | sort > "$kit/verification/imports.txt"
# The unwind personality may be listed for R_ARM_NONE exception table records.
# A real undefined dependency would fail the final --no-undefined test link.
grep -vx '__aeabi_unwind_cpp_pr0' "$kit/verification/imports.txt" > "$scratch/required"
[[ $(cat "$scratch/required") == material_board_fault ]] || fail "Unexpected board dependencies."
grep -aFq -- "$AVH_HOME_SOURCE" "$obj" || fail "Missing source fingerprint."
if grep -aFq -e "$PWD/" -e "$HOME/" "$obj"; then fail "Host path in the ARM object."; fi
tools/neon-check.sh audit "$obj" | tee "$kit/verification/neon.txt"
tools/neon-check.sh compare "$lib" | tee -a "$kit/verification/neon.txt"
cp panel/port/material_home.h "$kit/application/"
jq '[.[] | .sections[].rows[] | select(.kind=="range" or .kind=="choice" or .kind=="toggle" or .id=="contrast")
    | if .id=="contrast" then .kind="toggle"|.initial=0 else . end] | unique_by(.id)' \
    state/pages.json > "$kit/application/settings.json"
cp docs/RECEIVER.md "$kit/README.md"
tools/arm-notices.sh "$kit"

# This independent C consumer is compiled *after* the object is sealed. It
# receives test coordinates and returns RGBA pixels, status and saved bytes.
clang --target=armv7a-none-eabi -std=c11 -marm -mfloat-abi=soft \
    -ffreestanding -fno-builtin -Werror -Wall -Wextra -O2 \
    -c panel/tests/receiver_link.c -o "$scratch/check.o"
ld.lld -m armelf -static -e _start --no-undefined --gc-sections \
    "$scratch/check.o" "$obj" -o "$scratch/consumer"
target/release/examples/receiver_capture "$scratch/consumer" "$kit/screens" |
    tee "$kit/verification/receiver.txt"
captures=$(find "$kit/screens" -name '*.png' -type f -printf . | wc -c)
[[ $captures == 94 ]] || fail "Incomplete receiver gallery ($captures)."
if ! diff -qr -x README.md docs/receiver "$kit/screens"; then
    out=$(mktemp -d "$PWD/out/receiver-captures.XXXXXXXX")
    mv "$kit/screens" "$out/"
    fail "The gallery changed. Review $out/screens and update docs/receiver before packaging."
fi
settings=$(jq length "$kit/application/settings.json")
peak=$(awk '/peak heap/{print $(NF-1)}' "$kit/verification/receiver.txt")
stack=$(awk '/stack high-water mark/{print $(NF-1)}' "$kit/verification/receiver.txt")
passed=$(awk '/^test result: ok\./{n+=$4}END{print n+0}' out/receiver-tests.log)
grep -q '^test home::tests::every_category_and_choice_uses_actual_touch_hitboxes .* ok$' out/receiver-tests.log ||
    fail "Missing choice navigation test."
read -r code data bss < <(llvm-size "$obj" | awk 'NR==2{print $1,$2,$3}')
tools/source.sh "$kit/source.zip"
consistent
jq -n --arg source "$AVH_HOME_SOURCE" --arg object "$(digest "$obj")" \
    --argjson peak "$peak" --argjson stack "$stack" --argjson passed "$passed" --argjson captures "$captures" \
    --argjson settings "$settings" --argjson code "$code" --argjson data "$data" --argjson bss "$bss" \
    --arg rust "$(rustc --version)" '{
    product:"Material 06",receiver:"Pioneer AVH-Z5190BT",kind:"receiver application link kit",
    source_sha256:$source,object_sha256:$object,rust:$rust,target:"armv7a-none-eabi",
    entry:"material_run",format:"ELF32 ARM relocatable",abi:1,arena_min_bytes:6291456,
    object_sections_bytes:{text:$code,data:$data,bss:$bss},
    verification:{rust_tests:$passed,execution:"ARM user-mode instruction emulation, separate C caller",
        peak_test_heap_bytes:$peak,stack_high_water_bytes:$stack,
        screen_captures:$captures,detail_pages:65,choice_lists:79,readable_settings:$settings,
        matches_gallery:true,profile_round_trip:true,stale_gesture_rejected:true},
    audio:{input:"stereo or already decoded 5.1 / 5.1.4 PCM",apple_music_atmos:false},
    hardware_validated:false,flashable:false,updater_acceptance:null,physical_recovery:null,
    includes_pioneer_firmware:false,wireless_carplay_verified:false,wireless_android_auto_verified:false,
    missing:"Pioneer board startup, display and input ownership, safety priority, source and audio routing"
}' > "$kit/receiver.json"
(
    cd "$kit"
    find . -type f ! -path './SHA256SUMS' -print0 | sort -z | xargs -0 sha256sum > SHA256SUMS
    sha256sum --quiet --check SHA256SUMS
    find . -type f -exec touch --date=@1542223442 {} +
)
id=$(digest "$kit/SHA256SUMS")
name=AVH-Z5190BT-Material06-${id:0:12}
archive=$name-application.zip
mv "$kit" "$scratch/$name"
(
    cd "$scratch"
    find "$name" -type f -print | sort | zip -q -X "$archive" -@
    unzip -tqq "$archive"
    sha256sum "$archive" > "$archive.sha256"
)
# Never replace a previous kit, archive or directory containing user edits.
for f in "$name" "$archive" "$archive.sha256"; do
    [[ ! -L Builds/$f ]] || fail "Unexpected symlink at Builds/$f"
    if [[ -e Builds/$f ]]; then
        diff --no-dereference -qr "Builds/$f" "$scratch/$f" || fail "Existing copy differs at Builds/$f."
    else
        mv -T "$scratch/$f" "Builds/$f"
    fi
done
[[ ! -e Builds/receiver-latest || -L Builds/receiver-latest ]] || fail "Builds/receiver-latest is occupied."
ln -s "$name" "$scratch/receiver-latest"
mv -fT "$scratch/receiver-latest" Builds/receiver-latest
echo "Receiver application and source in Builds/$archive"
echo "ARM link kit only. No USB image. Board startup and physical recovery remain untested."
