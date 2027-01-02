#!/usr/bin/env bash
# Assemble and verify a local-only native Home candidate for CVJ2791-G 8.11.
# Never names output as an installable update, never writes USB/devices, and
# never packages vendor firmware into any public archive.
set -euo pipefail
cd "$(dirname "$0")/.."
export LC_ALL=C TZ=UTC
umask 022
ulimit -c 0

fail() { echo "$*" >&2; exit 1; }
digest() { sha256sum "$1" | cut -d' ' -f1; }
consistent() {
    [[ $AVH_HOME_SOURCE == "$(tools/source.sh --digest)" ]] ||
        fail "Source changed during the build. Restart ./build.sh receiver-native."
}

[[ ${AVH_HOME_SOURCE:-} =~ ^[0-9a-f]{64}$ ]] || fail "Run ./build.sh receiver-native at the project root."
consistent

mkdir -p Builds
[[ ! -L Builds && -d Builds ]] || fail "Expected a local Builds folder."
[[ -f firmware/CVJ2791-G.avh && ! -L firmware/CVJ2791-G.avh ]] ||
    fail "Missing pinned stock image firmware/CVJ2791-G.avh."
if [[ $# == 0 ]]; then
    [[ -f tools/lib/libunicorn.so && -r tools/lib/libunicorn.so ]] ||
        fail "Missing local Unicorn runtime at tools/lib/libunicorn.so. Run ./build.sh receiver-native."
    [[ -x tools/bin/unsquashfs ]] ||
        fail "Missing local unsquashfs at tools/bin/unsquashfs. Run ./build.sh receiver-native."
    [[ -f tools/native-check.rs ]] ||
        fail "Missing tools/native-check.rs."
    [[ -f tools/light-check.rs ]] ||
        fail "Missing tools/light-check.rs."
    [[ -f tools/sound-check.rs ]] ||
        fail "Missing tools/sound-check.rs."
    [[ -f tools/sources-check.rs ]] ||
        fail "Missing tools/sources-check.rs."
    [[ -f panel/port/avh811/light.h ]] ||
        fail "Missing panel/port/avh811/light.h."
    [[ -f panel/port/avh811/sound.h ]] ||
        fail "Missing panel/port/avh811/sound.h."
    [[ -f panel/port/avh811/alignment.h ]] ||
        fail "Missing panel/port/avh811/alignment.h."
    [[ -f panel/port/avh811/pairing.h ]] ||
        fail "Missing panel/port/avh811/pairing.h."
    [[ -f panel/port/avh811/sources.h ]] ||
        fail "Missing panel/port/avh811/sources.h."
    [[ -x target/release/pioneer ]] ||
        fail "Missing target/release/pioneer. Run ./build.sh receiver-native."
    [[ -x target/release/examples/receiver_capture ]] ||
        fail "Missing target/release/examples/receiver_capture. Run ./build.sh receiver-native."
    [[ -x target/release/examples/compact_stress ]] ||
        fail "Missing target/release/examples/compact_stress. Run ./build.sh receiver-native."
    [[ -f panel/tests/compact_harness.c ]] ||
        fail "Missing panel/tests/compact_harness.c."
    [[ -f panel/examples/compact_stress.rs ]] ||
        fail "Missing panel/examples/compact_stress.rs."
    [[ -f state/pages.json && ! -L state/pages.json ]] ||
        fail "Missing state/pages.json."
elif [[ $# != 1 || ! $1 =~ ^vm(-test|-material|-native|-native-test|-bench|-native-bench|-display-test)?$ ]]; then
    fail "Unknown native target."
fi

stock_before=$(digest firmware/CVJ2791-G.avh)

# Relative scratch path under Builds is required by `pioneer native-assemble`.
scratch=$(mktemp -d Builds/.native.XXXXXXXX)
trap 'rm -rf -- "$scratch"' EXIT
mkdir -p "$scratch/logs"

cflags=(
    --target=armv7a-none-eabi
    -marm
    -mfloat-abi=soft
    -mno-unaligned-access
    -ffreestanding
    -fno-builtin
    -fno-stack-protector
    -fno-strict-aliasing
    -Werror
    -Wall
    -Wextra
    -O2
    -fdata-sections
    -ffunction-sections
)

ldflags=()
profile=receiver
case ${1:-} in
    vm|vm-bench|vm-display-test)
        profile=controller-vm
        cflags+=(-DAVH_VM_DISPLAY)
        ldflags+=(-u avh_vm_refresh)
        ;;
esac
clang "${cflags[@]}" -std=c11 -fstack-usage \
    -c panel/port/avh811/controller.c -o "$scratch/controller.o"
clang "${cflags[@]}" \
    -c panel/port/avh811/task.S -o "$scratch/task.o"
[[ -f "$scratch/controller.su" && -s "$scratch/controller.su" ]] ||
    fail "Missing stack usage report from controller.c."
check_strict_alignment() {
    llvm-readelf -A "$1" | awk '
        /TagName: CPU_unaligned_access/ {
            if (getline <= 0 || $0 !~ /Description: Not Permitted/) exit 1
            ok = 1
        }
        END { exit !ok }
    ' || fail "Expected strict alignment (CPU_unaligned_access: Not Permitted) in $1."
}
check_strict_alignment "$scratch/controller.o"
check_strict_alignment "$scratch/task.o"

sealed=Builds/receiver-latest/application/material-home.o
raw_lib=target/armv7a-none-eabi/$profile/libavh_panel.a
panel_input=""
panel_kind=""
if [[ $profile == receiver && -f "$sealed" ]] &&
    grep -aFq -- "$AVH_HOME_SOURCE" "$sealed" &&
    llvm-nm -gP --defined-only "$sealed" | awk '
        $1 == "material_native_start" { a = 1 }
        $1 == "material_native_pixels" { b = 1 }
        $1 == "material_native_dirty" { dirty = 1 }
        $1 == "material_native_simd" { simd = 1 }
        $1 == "material_native_anim" { anim = 1 }
        $1 == "material_cover" { cover = 1 }
        $1 == "material_native_cover" { native_cover = 1 }
        $1 == "material_bt_art" { bt_art = 1 }
        $1 == "material_native_sound" { c = 1 }
        $1 == "material_native_seed" { d = 1 }
        $1 == "material_native_stage" { e = 1 }
        $1 == "material_native_stage_seed" { f = 1 }
        $1 == "material_native_tone" { tone = 1 }
        $1 == "material_native_tone_seed" { tone_seed = 1 }
        $1 == "material_clock" { g = 1 }
        $1 == "material_display_report" { h = 1 }
        $1 == "material_native_display_report" { display = 1 }
        $1 == "material_native_volume" { vol = 1 }
        $1 == "material_native_telemetry" { telem = 1 }
        $1 == "material_native_catalog" { catalog = 1 }
        $1 == "material_native_log" { has_log = 1 }
        $1 == "material_native_action_take" { act = 1 }
        $1 == "material_native_dial_take" { dial = 1 }
        $1 == "material_native_prefs" { prefs = 1 }
        $1 == "material_native_prefs_restore" { prefs_restore = 1 }
        $1 == "material_playback" { i = 1 }
        $1 == "material_projection" { j = 1 }
        $1 == "MATERIAL_SOURCE" { k = 1 }
        END { exit !(a && b && c && d && e && f && g && h && i && j && k && tone && tone_seed && display && vol && telem && catalog && has_log && act && dirty && simd && anim && cover && native_cover && bt_art && prefs && prefs_restore && dial) }
    '; then
    panel_input="$sealed"
    panel_kind="sealed-object"
elif [[ -f "$raw_lib" ]] && grep -aFq -- "$AVH_HOME_SOURCE" "$raw_lib"; then
    panel_input="$raw_lib"
    panel_kind="raw-archive"
else
    fail "No up-to-date Material ARM object or archive matches source $AVH_HOME_SOURCE."
fi

ld.lld -m armelf -static --no-undefined --gc-sections "${ldflags[@]}" \
    -T panel/port/avh811/controller.ld \
    "$scratch/controller.o" "$scratch/task.o" "$panel_input" \
    -o "$scratch/controller.elf"
check_strict_alignment "$scratch/controller.elf"
tools/neon-check.sh audit "$scratch/controller.elf" | tee "$scratch/logs/neon-audit.log"
llvm-objcopy -O binary "$scratch/controller.elf" "$scratch/controller.bin"

if grep -aFq -e "$PWD/" -e "$HOME/" "$scratch/controller.bin"; then
    fail "Host path leaked into controller.bin."
fi

# Where the controller keeps the result of its NEON check, and the check itself.
neon=()
for symbol in avh_neon_on material_native_simd; do
    address=$(llvm-nm -gP --defined-only "$scratch/controller.elf" | awk -v s="$symbol" '$1 == s {print $3}')
    [[ $address =~ ^[0-9a-f]+$ ]] || fail "Missing $symbol in the controller."
    neon+=("$((16#$address))")
done
export AVH_NEON="${neon[*]}"

target/release/pioneer native-assemble "$scratch" | tee "$scratch/logs/native-assemble.log"

candidate="$scratch/CVJ2791-G.avh.candidate"
image_json="$scratch/image.json"
[[ -f "$candidate" && ! -L "$candidate" ]] || fail "Missing assembled candidate image."
[[ -f "$image_json" && ! -L "$image_json" ]] || fail "Missing assembled image.json."
[[ "$(digest firmware/CVJ2791-G.avh)" == "$stock_before" ]] ||
    fail "Stock firmware input changed during assembly."

if [[ $# == 1 ]]; then
    consistent
    state_addr=$(jq -er '.application.symbols.state | tostring' "$image_json")
    mkdir -p out/native
    cp "$scratch/controller.su" out/native/controller.su
    case "$1" in
        vm|vm-bench|vm-display-test)
            refresh=$(llvm-nm -gP --defined-only "$scratch/controller.elf" | awk '$1 == "avh_vm_refresh" {print "0x"$3}')
            [[ $refresh =~ ^0x[0-9a-fA-F]+$ ]] || fail "Missing VM refresh callback"
            args=(--layer "$refresh")
            # tools/real-adapter/build.sh packages the same window.
            if [[ -n ${AVH_VM_KEEP:-} ]]; then
                install -m644 "$candidate" "$AVH_VM_KEEP/controller.avh"
                echo "$state_addr $refresh" > "$AVH_VM_KEEP/controller.args"
            fi
            if [[ $1 == vm-display-test ]]; then args+=(--test); fi
            if [[ $1 == vm-bench ]]; then args+=(--bench); fi
            tools/firmware-vm.sh --candidate "$candidate" "$state_addr" "${args[@]}" ;;
        vm-native) tools/firmware-vm.sh --candidate "$candidate" "$state_addr" ;;
        vm-native-bench) tools/firmware-vm.sh --candidate "$candidate" "$state_addr" --bench ;;
        vm-test|vm-native-test)
            if [[ $1 == vm-test ]]; then
                LD_LIBRARY_PATH="tools/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
                    out/native/controller-vm "$candidate" vm-test "$state_addr"
            fi
            tools/firmware-vm.sh --candidate "$candidate" "$state_addr" --test ;;
        vm-material)
            LD_LIBRARY_PATH="tools/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
                out/native/controller-vm "$candidate" vm "$state_addr" ;;
    esac
    exit 0
fi

use_prebuilt_log() {
    local name=$1
    local log="out/native/$name.log"
    local stamp="out/native/$name.stamp"
    [[ -f "$log" && ! -L "$log" && -f "$stamp" && ! -L "$stamp" ]] || return 1
    [[ "$(cat "$stamp")" == "$AVH_HOME_SOURCE $(digest "$log")" ]] || return 1
    cp "$log" "$scratch/logs/$name.log"
}

# Required isolated ARM32 CPU verification of panel/port/avh811/light.h against
# the stock 8.11 brightness/dimmer routines (reuse Make's stamped run if current).
if ! use_prebuilt_log light-check; then
    rustc --edition=2021 -L tools/lib -O -D warnings tools/light-check.rs -o "$scratch/light-check"
    light_harness="$scratch/light-harness"
    [[ ! -e "$light_harness" ]] || fail "Expected absent light harness directory at $light_harness."
    LD_LIBRARY_PATH=tools/lib "$scratch/light-check" "$light_harness" < firmware/CVJ2791-G.avh |
        tee "$scratch/logs/light-check.log"
    [[ "$(digest firmware/CVJ2791-G.avh)" == "$stock_before" ]] ||
        fail "Stock firmware input changed during light-check."
fi

# Required isolated ARM32 CPU verification of panel/port/avh811/sound.h and
# stock 8.11 audio dispatch and readback (reuse Make's stamped run if current).
if ! use_prebuilt_log sound-check; then
    rustc --edition=2021 -L tools/lib -D warnings -O tools/sound-check.rs -o "$scratch/sound-check"
    sound_harness="$scratch/sound-harness"
    [[ ! -e "$sound_harness" ]] || fail "Expected absent sound harness directory at $sound_harness."
    LD_LIBRARY_PATH=tools/lib "$scratch/sound-check" "$sound_harness" |
        tee "$scratch/logs/sound-check.log"
    [[ "$(digest firmware/CVJ2791-G.avh)" == "$stock_before" ]] ||
        fail "Stock firmware input changed during sound-check."
fi

# Required isolated ARM32 CPU verification of panel/port/avh811/sources.h
# against mock routes and resolved India 8.11 VMAs (reuse stamped run if current).
if ! use_prebuilt_log sources-check; then
    rustc --edition=2021 -O -D warnings -L tools/lib tools/sources-check.rs -o "$scratch/sources-check"
    sources_harness="$scratch/sources-harness"
    [[ ! -e "$sources_harness" ]] || fail "Expected absent sources harness directory at $sources_harness."
    LD_LIBRARY_PATH=tools/lib "$scratch/sources-check" \
        --work "$sources_harness" --firmware firmware/CVJ2791-G.avh |
        tee "$scratch/logs/sources-check.log"
    [[ "$(digest firmware/CVJ2791-G.avh)" == "$stock_before" ]] ||
        fail "Stock firmware input changed during sources-check."
fi

# Compare the distance controls with the stock editor and run the guard
# tables against the same headers as the packaged controller.
(
    clang -std=c11 -Wall -Wextra -Werror -O2 tools/pairing-check.c -o "$scratch/pairing-check"
    "$scratch/pairing-check"
    clang -std=c11 -Wall -Wextra -Werror -Wno-unused-function -O2 tools/alignment-check.c -o "$scratch/alignment-check"
    "$scratch/alignment-check"
    tools/phone-volume-check.sh
    tools/prefs-check.sh
    rustc --edition=2021 -O -D warnings -L tools/lib tools/alignment-stock.rs -o "$scratch/alignment-stock"
    LD_LIBRARY_PATH=tools/lib "$scratch/alignment-stock"
) | tee "$scratch/logs/controls-check.log"

# Always build and verify strict alignment of the freestanding ARM compact harness
# (reused by both the normal stress gate if not stamped and --gallery below).
clang --target=armv7a-none-eabi -std=c11 -marm -mfloat-abi=soft \
    -mno-unaligned-access -ffreestanding -fno-builtin -Werror -Wall -Wextra -O2 \
    -c panel/tests/compact_harness.c -o "$scratch/compact_harness.o"
check_strict_alignment "$scratch/compact_harness.o"
ld.lld -m armelf -static -e _start --no-undefined --gc-sections \
    "$scratch/compact_harness.o" "$panel_input" -o "$scratch/compact-stress"

# Required ARM memory budget regression. See compact-stress.log for render counts.
if ! use_prebuilt_log compact-stress; then
    target/release/examples/compact_stress "$scratch/compact-stress" |
        tee "$scratch/logs/compact-stress.log"
fi

if [[ -x out/native/native-check && ! -L out/native/native-check &&
      -f out/native/native-check.inputs && ! -L out/native/native-check.inputs ]] &&
    sha256sum --quiet --check out/native/native-check.inputs; then
    native_check_bin=out/native/native-check
else
    rustc --edition=2021 -L tools/lib -O -D warnings tools/native-check.rs -o "$scratch/native-check"
    native_check_bin="$scratch/native-check"
fi

state_addr=$(jq -er '.application.symbols.state | tostring' "$image_json")
[[ $state_addr =~ ^[0-9]+$ ]] || fail "Invalid decimal state address in image.json."

screens="$scratch/screens"
[[ ! -e "$screens" ]] || fail "Expected absent screens directory at $screens."

LD_LIBRARY_PATH=tools/lib "$native_check_bin" "$candidate" "$screens" "$state_addr" |
    tee "$scratch/logs/native-check.log"
[[ -d "$screens" ]] || fail "native-check did not create $screens."

expected_screens=(home equalizer subwoofer display settings spatial atmos)
for screen in "${expected_screens[@]}"; do
    [[ -f "$screens/$screen.rgba" && -s "$screens/$screen.rgba" ]] ||
        fail "Missing raw native frame $screen.rgba."
done

target/release/examples/receiver_capture --encode-native "$screens" |
    tee "$scratch/logs/encode-native.log"

for screen in "${expected_screens[@]}"; do
    [[ -f "$screens/$screen.png" && -s "$screens/$screen.png" ]] ||
        fail "Missing encoded native screenshot $screen.png."
done

# Remove only intermediate raw .rgba frames generated inside this build's scratch dir.
for screen in "${expected_screens[@]}"; do
    rm -f -- "$screens/$screen.rgba"
done
if compgen -G "$screens/*.rgba" >/dev/null; then
    fail "Unexpected leftover raw .rgba files in $screens."
fi

pkg="$scratch/package"
mkdir -p "$pkg"/{logs,screens}

details_dir="$pkg/screens/details"
[[ ! -e "$details_dir" && ! -L "$details_dir" ]] ||
    fail "Expected absent gallery directory at $details_dir."
target/release/examples/compact_stress "$scratch/compact-stress" --gallery "$details_dir" |
    tee "$scratch/logs/compact-gallery.log"
[[ -d "$details_dir" && ! -L "$details_dir" ]] ||
    fail "compact_stress --gallery did not create local directory $details_dir."
{
    jq -er '.[].sections[].id | select(type == "string" and length > 0) | "\(. ).png"' state/pages.json
    printf 'home-with-clock.png\n'
} | sort -u > "$scratch/expected-details.txt"
expected_detail_count=$(wc -l < "$scratch/expected-details.txt")
[[ $expected_detail_count == 66 ]] ||
    fail "Expected 66 gallery PNGs (65 catalog pages + home-with-clock), got $expected_detail_count."
if find "$details_dir" -mindepth 1 \( -type l -o ! -type f -o -size 0 \) | grep -q .; then
    fail "Invalid entry (symlink, non-file, or empty file) in $details_dir."
fi
(cd "$details_dir" && find . -mindepth 1 -maxdepth 1 -type f -printf '%f\n' | sort) > "$scratch/actual-details.txt"
diff -u "$scratch/expected-details.txt" "$scratch/actual-details.txt" ||
    fail "Gallery PNG set in $details_dir disagrees with expected 66 files."

cp "$candidate" "$pkg/CVJ2791-G.avh.candidate"
cp "$image_json" "$pkg/image.json"
cp "$scratch/controller.elf" "$pkg/controller.elf"
cp "$scratch/controller.bin" "$pkg/controller.bin"
for screen in "${expected_screens[@]}"; do
    cp "$screens/$screen.png" "$pkg/screens/$screen.png"
done

cp "$scratch/controller.su" "$pkg/logs/controller.su"
for log in native-assemble.log neon-audit.log light-check.log sources-check.log controls-check.log compact-stress.log compact-gallery.log encode-native.log; do
    sed -E "s|$pkg/||g; s|$scratch/||g; s|out/native/\.compact\.[^/]+/||g; s/; finished in [0-9.]+s//g" "$scratch/logs/$log" > "$pkg/logs/$log"
    if grep -aFq -e "$PWD/" -e "$HOME/" "$pkg/logs/$log"; then
        fail "Host path leaked into packaged log $log."
    fi
done
# Strip volatile rustc test timing and sort contiguous `test ...` blocks in sound-check.log.
sed -E "s|$scratch/||g; s/; finished in [0-9.]+s//g" "$scratch/logs/sound-check.log" |
    awk '
        /^test / { buf[++n] = $0; next }
        {
            if (n > 0) {
                for (i = 1; i <= n; i++) for (j = i + 1; j <= n; j++) if (buf[i] > buf[j]) { t = buf[i]; buf[i] = buf[j]; buf[j] = t }
                for (i = 1; i <= n; i++) print buf[i]
                n = 0
            }
            print
        }
        END {
            if (n > 0) {
                for (i = 1; i <= n; i++) for (j = i + 1; j <= n; j++) if (buf[i] > buf[j]) { t = buf[i]; buf[i] = buf[j]; buf[j] = t }
                for (i = 1; i <= n; i++) print buf[i]
            }
        }
    ' > "$pkg/logs/sound-check.log"
if grep -aFq -e "$PWD/" -e "$HOME/" "$pkg/logs/sound-check.log"; then
    fail "Host path leaked into packaged log sound-check.log."
fi
# Sort parallel scenario lines and strip volatile job-count/scratch details for reproducibility.
{
    (grep -Ev '^\[' "$scratch/logs/native-check.log" || true) |
        sed -E "s|$scratch/||g; s/ \(jobs=[0-9]+\)//g"
    (grep -E '^\[' "$scratch/logs/native-check.log" || true) |
        sed "s|$scratch/||g" | sort
} > "$pkg/logs/native-check.log"
(cd "$scratch" && llvm-size controller.elf) > "$pkg/logs/sections.txt"
{
    printf 'source_sha256=%s\n' "$AVH_HOME_SOURCE"
    printf 'panel_input_kind=%s\n' "$panel_kind"
    printf 'panel_input_sha256=%s\n' "$(digest "$panel_input")"
    printf 'state_address_decimal=%s\n' "$state_addr"
} > "$pkg/logs/build-inputs.txt"
if [[ -f out/native-package-tests.log ]]; then
    {
        grep -E '^test .* ok$' out/native-package-tests.log | sort
        awk '/^test result: ok\./ { total += $4 } END { printf "passed=%d\n", total + 0 }' \
            out/native-package-tests.log
    } > "$pkg/logs/package-tests.log"
fi

tools/arm-notices.sh "$pkg"

# Source archive contains only allow-listed project sources, never firmware or candidates.
tools/source.sh "$pkg/source.zip"

cat > "$pkg/DO-NOT-FLASH.txt" <<'EOF'
AVH-Z5190BT 8.11 (India /XNID) — Local-Only Native Home Candidate (Material 07)
================================================================================

DO NOT FLASH THIS CANDIDATE. DO NOT COPY TO USB MEDIA. DO NOT RENAME TO
CVJ2791-G.avh OR TREAT AS AN INSTALLABLE UPDATE.

What this private folder contains:
- CVJ2791-G.avh.candidate : Local-only engineering candidate assembled from the
  pinned stock 8.11 image with the cooperative ARM32 Home application linked
  into the unused XIP slot and verified for all 37 container word-sums and
  exact byte-for-byte stock rollback.
- image.json              : Assembly manifest, symbol addresses, hashes, and
  unverified-status flags.
- controller.elf/.bin     : Linked ARM32 Home application ELF and raw binary.
- screens/*.png           : 7 emulated native screens (home, equalizer,
  subwoofer, display, settings, spatial, atmos) rendered from the assembled
  CVJ2791-G.avh.candidate under Unicorn ARM32 CPU fixtures (native-check).
- screens/details/*.png   : All catalog settings pages plus home-with-clock.png
  rendered separately by the native ARM compact_stress
  QEMU compact harness with synthetic inputs (not physical hardware captures).
- logs/                   : Stack usage, assembly, isolated stock dimmer
                            service check (light-check.log), isolated stock
                            EQ/subwoofer/Stage/tone check (sound-check.log),
                            isolated six-source routing check (sources-check.log),
                            PIN and time alignment checks (controls-check.log),
                            native ARM budget stress and gallery checks
                            (compact-stress.log, compact-gallery.log),
                            emulation, encoding, section size, and package
                            test logs.
- licenses/               : Font, icon and ARM Rust dependency notices.
- source.zip              : Reproducible editable source archive (contains NO
  Pioneer firmware or candidate image).
- SHA256SUMS              : SHA-256 digests for every file in this folder.

Explicit limits and unverified areas:
- Real unit support, hardware execution, physical boot, Pioneer USB updater
  acceptance, hardware rollback, and physical recovery are UNKNOWN / NOT
  validated (only file-level byte-for-byte stock round-trip is verified in
  software).
- Memory layout uses a single early stock_morecore reservation before any tasks
  (0x1d0038 bytes covering 0xa11b0ec8..0xa1380f00: 64 KiB local data/stack plus
  a fixed 0x1c0000 / 1,835,008 B arena at 0xa11c0f00, leaving 2,552,064 B of
  stock heap and zero late stock_malloc calls). Guard fallback retires Home in
  RAM only and is NOT physical hardware recovery.
- Wireless CarPlay and Wireless Android Auto are NOT verified.
- Native routing uses Pioneer services for eligible source changes and
  supported playback controls. The Bluetooth player reads title, artist and
  album independently. See logs/sources-check.log for the emulated tests.
  Phone projection hands off to existing wired USB CarPlay and Android Auto
  sessions. Verify actual phone metadata and controls on the receiver.
- Material includes Files and Track list, FM program type search, station
  memory, guidance audio, DVD language settings, video and photo screen
  fit, MIXTRAX Custom effects, illumination Memo and button assignments
  for already learned direct steering inputs. The controller tests verify
  service requests and feedback against synthetic receiver state.
- The Task-31 bridge (sound.h) uses stock_audio_value and stock_audio_cmd
  for user-initiated EQ, Stage (balance/fader) and subwoofer adjustments,
  including subwoofer level steps. Bass Boost, Loudness, Auto Level and
  Sound Retriever use the same stock UI services for explicit edits when
  enabled. Preamp stays local. A separate controller action queue handles
  master volume, mute, speaker level steps and active input trim. Steering
  wheel changes use receiver feedback without replaying physical keys.
  CPU checks cover dispatch and readback in logs/sound-check.log and
  logs/native-check.log. Physical DSP response, button assignments,
  persistence and playback remain unverified.
- The examined stock 8.11 phone projection and Linux-to-DSP PCM paths carry
  at most two channels, ruling out native multichannel Apple Music Atmos
  projection on this firmware.
- Stock dimmer/illumination service integration (stock_picture_adjust,
  stock_backlight_duty, stock_dimmer_mode via light.h) preserves thermal
  caps. The receiver clock is read through stock_datetime_get. Only a
  reviewed change while parked may request stock_datetime_set.
  See logs/light-check.log and logs/native-check.log. The
  automatic dimmer activates only after explicit Schedule or
  Headlights selection, and physical backlight luminance, sub-MCU step timing,
  thermal sensor response, and live clock/illumination behavior remain
  unverified on real hardware.
- No LCD clock, VSYNC, or display refresh-rate changes are made; refresh rate
  readback remains unknown (0 mHz).
- Reset vector, kernel tasks, updater, Linux payload, and product/version
  trailer remain unchanged from stock 8.11.

Verify local file integrity with:
  sha256sum --check SHA256SUMS
EOF

consistent
[[ "$(digest firmware/CVJ2791-G.avh)" == "$stock_before" ]] ||
    fail "Stock firmware input changed during build."

(
    cd "$pkg"
    find . -type f ! -path './SHA256SUMS' -print0 | sort -z | xargs -0 sha256sum > SHA256SUMS
    sha256sum --quiet --check SHA256SUMS
    find . -type f -exec touch --date=@1542223442 {} +
)

id=$(digest "$pkg/SHA256SUMS")
name="AVH-Z5190BT-Material07-${id:0:12}"
dest="Builds/$name"

chmod 700 "$pkg"
[[ ! -L "$dest" ]] || fail "Unexpected symlink at $dest"
if [[ -e "$dest" ]]; then
    diff --no-dereference -qr "$dest" "$pkg" || fail "Existing copy differs at $dest."
else
    mv -T "$pkg" "$dest"
fi

[[ ! -e Builds/native-latest || -L Builds/native-latest ]] ||
    fail "Builds/native-latest is occupied."
ln -s "$name" "$scratch/native-latest"
mv -fT "$scratch/native-latest" Builds/native-latest

echo "Native local-only candidate package in $dest (Builds/native-latest -> $name)."
echo "DO NOT FLASH. Keep off USB media. Hardware boot, updater acceptance and physical recovery remain unverified."
