#!/usr/bin/env bash
# Publish a tested local build as one directory. No external upload or USB export.
set -euo pipefail
cd "$(dirname "$0")/.."
export LC_ALL=C
check_source(){
    [[ $(tools/source.sh --digest) == "$(cat out/source-before.sha256)" ]] ||
        { echo 'Source changed during the build. Start a new ./build.sh release.' >&2;exit 1; }
}
check_source
target/release/pioneer check-pack
(cd third_party/material && sha256sum --check --quiet SHA256SUMS)
(cd out/experimental-container && sha256sum --check --quiet SHA256SUMS)
report=analysis/container-tests.json
jq -e --slurpfile pack analysis/experimental-container.json --slurpfile base analysis/controls.json '
    .kernel_decoder_ran_in_arm_emulation == true and .all_streams_match_liblzma == true and
    .stock_kernel_booted == false and .storage_read_sizes == [1024,4096] and
    .streams >= 100 and .decodes == 2 * .streams and .kernel_sha256 == $base[0].linux.kernel_sha256 and
    .container_sha256 == $pack[0].sha256 and .runtime_sha256 == $pack[0].runtime_sha256
' analysis/stock-xz.json >/dev/null
# Associate the complete test run with the exact bytes which are about to ship.
jq -e '.flashable == false and .end_to_end_phone_sessions_verified.wireless_carplay == false and
    .end_to_end_phone_sessions_verified.wireless_android_auto == false and
    (.inputs_sha256|length)==5 and (.milestones|length)>=25 and .milestones.finish=="PASS" and
    .startup.stock_busybox_rcs == true and .startup.entry_screen == "Home" and
    .startup.physical_display_verified == false and (.startup.milestones|length)==11 and .startup.milestones.illumination != null and
    .startup.milestones.spatial != null and .startup.local_joc_monitor_frames == 9248 and
    .startup.initial_theme == "Dark" and .startup.initial_day_request == 100 and
    .startup.milestones.finish == "PASS" and .startup.milestones.video != null' "$report" >/dev/null
check_inputs(){
    jq -r '.inputs_sha256|to_entries[]|"\(.value)  \(.key)"' "$1" | sha256sum --quiet --check
}
check_inputs "$report"
[[ $(sha256sum < out/vm/container.log | cut -d' ' -f1) == "$(jq -r .boot_log_sha256 "$report")" ]]
[[ $(sha256sum < out/vm/startup.log | cut -d' ' -f1) == "$(jq -r .startup.startup_log_sha256 "$report")" ]]
tests(){
    awk '/^test result: ok\./ {total += $4} END {if(total<=0)exit 1; print total}' "$1"
}
workspace=$(tests out/tests.log)
codecs=$(tests out/codecs.log)
grep -q '^Audio checks passed' out/audio-tests.log
[[ $(grep -Fxc 'AVH-LIVE PASS' out/boot-tests.log) == 2 ]]
[[ $(grep -Fxc 'AVH-STOCK PASS' out/boot-tests.log) == 2 ]]
grep -q '^AVH-RESTORE PASS' out/boot-tests.log
for edition in material stock;do
    if [[ $edition == stock ]];then
        image=firmware/CVJ2791-G.avh
    else
        image=out/experimental-container/CVJ2791-G.avh
    fi
    sum=$(sha256sum < "$image" | cut -d' ' -f1)
    grep -Fxq "AVH-INSTALL $edition verified $sum" out/boot-tests.log
    grep -Fxq "AVH-SELECTED $edition $sum" out/boot-tests.log
done
grep -q '^Live boot passed' out/boot-tests.log
grep -q '^AVH profile passed' out/boot-tests.log
grep -q '^AVH restart passed' out/boot-tests.log
grep -q '^AVH live audio passed' out/boot-tests.log
grep -q '^ARM panel passed' out/panel-tests.log
grep -q '^ARM spatial controls passed' out/panel-tests.log
grep -q '^ARM audio passed' out/panel-tests.log
# Record whether every checked-in screenshot was reproduced by this build.
# A deliberate UI edit can still be packaged before refreshing its gallery.
gallery_matches=false
if tools/screenshots.sh --check;then
    gallery_matches=true
else
    echo 'Gallery differs from live captures. See docs/screenshots/README.md.' >&2
fi
mkdir -p Builds
work=$(mktemp -d Builds/.stage.XXXXXXXX)
trap 'rm -rf -- "$work"' EXIT
base="$work/release"
mkdir -p "$base"/{out/vm,out/experimental-container,tools,reports}
cp README.md CHANGELOG.md headunit.html "$base/"
# Local copies only. Neither vendor image is part of the source ZIP or Git.
mkdir "$base/firmware"
cp firmware/CVJ2791-G.{avh,md5} "$base/firmware/"
(cd "$base/firmware" && md5sum --quiet --check CVJ2791-G.md5)
[[ $(sha256sum < "$base/firmware/CVJ2791-G.avh" | cut -d' ' -f1) == "$(jq -r .stock_avh_sha256 "$report")" ]]
cp -a docs "$base/"
mkdir "$base/fixtures"
cp -a fixtures/openjoc "$base/fixtures/"
cp out/experimental-container/{CVJ2791-G.avh,SHA256SUMS,DO-NOT-FLASH.txt} "$base/out/experimental-container/"
cp out/avh-bench-armv7 "$base/out/"
cp out/vm/{zImage,vexpress-v2p-ca9.dtb,bench-init.cpio.gz} "$base/out/vm/"
cp tools/boot-vm.sh tools/import-background.sh "$base/tools/"
cp tools/run-test.sh tools/run-panel.sh tools/run-boot.sh tools/bench-update.sh "$base/"
mkdir -p "$base/tools/bin"
cp tools/bin/unsquashfs "$base/tools/bin/"
cp target/release/avh-viewer target/release/pioneer "$base/tools/"
cp -a tools/qemu "$base/tools/"
cp -a out/panel out/boot "$base/out/"
cp analysis/{container-tests,experimental-container,runtime-image,board,controls,stock-xz}.json "$base/reports/"
cp analysis/{carplay-formats,android-channels,android-transport,dimmer,model-profiles,module-symbols}.csv "$base/reports/"
if [[ -f analysis/pioneer-wireless.json ]] &&
   jq -e --arg s "$(jq -r .stock_avh_sha256 "$report")" '.["AVH-Z5190BT"].sha256==$s' analysis/pioneer-wireless.json >/dev/null;then
    cp analysis/pioneer-wireless.json "$base/reports/"
fi
cp out/vm/{container,startup}.log out/{tests,codecs,audio-tests,panel-tests,boot-tests}.log "$base/reports/"
cp drivers/reference/multi_v7.config "$base/reports/"
cp out/source-before.sha256 "$base/reports/source.sha256"
cp state/pages.json state/coverage.json "$base/reports/"
tools/source.sh "$base/source.zip"
if [[ ${OFFLINE_KIT:-0} == 1 ]];then
    tools/make-offline.sh "$base/offline-inputs.tar.zst"
fi
jq -n --slurpfile menu state/pages.json --slurpfile xz analysis/stock-xz.json --slurpfile test "$report" --slurpfile pack analysis/experimental-container.json \
    --argjson gallery_matches "$gallery_matches" --argjson jobs "${JOBS:-1}" --argjson rust_tests "$workspace" --argjson codec_tests "$codecs" \
    --arg src "$(cat out/source-before.sha256)" --arg arch "$(uname -m)" --arg rust "$(rustc -V)" \
    --arg cargo "$(cargo -V)" --arg make "$(make -v|sed -n '1p')" --arg llvm "$(llvm-objdump --version|sed -n '1p')" \
    '[$menu[0][].sections[]] as $pages | [$pages[].rows[]] as $rows |
    {build:"AVH-Z5190BT 8.11 development build 05",scope:"Local ARM test package only. Keep off USB.",
      source_tree_sha256:$src,host:$arch,tools:{rust:$rust,cargo:$cargo,make:$make,llvm:$llvm},
      settings:{default_theme:($rows[]|select(.id=="theme_mode")|.options[.initial]),pages:($pages|length),
        rows:($rows|length),choice_lists:([$rows[]|select(.kind=="choice" or .id=="recipe" or .id=="slot")]|length),
        cold_restart_test:true,local_joc_monitor_frames:$test[0].startup.local_joc_monitor_frames,
        receiver_settings_verified:false},
      arm_viewer_test:true,jobs:$jobs,workspace_tests:$rust_tests,codec_tests:$codec_tests,guest_checks:($test[0].milestones|length),
      container_sha256:$pack[0].sha256,base_sha256:$pack[0].base_sha256,container_bytes:$pack[0].bytes,
      gallery_matches_captures:$gallery_matches,
      local_install:{launcher:"bench-update.sh",cold_boot_before_commit:true,
        material_sha256:$pack[0].sha256,stock_sha256:$pack[0].base_sha256,stock_readback_identical:true,
        stock_linux_booted_in_guest:true,factory_display_emulated:false,physical_updater_used:false},
      flashable:false,original_init_files_preserved:true,stock_startup_preserved:false,
      added_linux_service:$test[0].startup.service,guest_home_screen:$test[0].startup.entry_screen,
      startup_checks:($test[0].startup.milestones|length),interactive_boot_test:true,
      stock_kernel_decoder_xz_streams:$xz[0].streams,stock_kernel_booted:false,
      oem_gstreamer_appsink_test:true,physical_screen_ownership_verified:false,physical_radio_verified:false,
      real_phone_sessions:$test[0].end_to_end_phone_sessions_verified,apple_music_atmos_verified:false,
      physical_audio_display_verified:false,updater_acceptance:null,recovery_verified:false}' > "$base/BUILD.json"
(
    cd "$base"
    check_inputs reports/container-tests.json
    [[ $(sha256sum < reports/container.log | cut -d' ' -f1) == "$(jq -r .boot_log_sha256 reports/container-tests.json)" ]]
    [[ $(sha256sum < reports/startup.log | cut -d' ' -f1) == "$(jq -r .startup.startup_log_sha256 reports/container-tests.json)" ]]
    find . -type f ! -path ./SHA256SUMS -print0 | sort -z | xargs -0 sha256sum > SHA256SUMS
    sha256sum -c --quiet SHA256SUMS
)
check_source
fingerprint=$(sha256sum < "$base/SHA256SUMS" | cut -c1-12)
name="AVH-Z5190BT-8.11-lab05-$fingerprint"
dest=Builds/$name
if [[ -e "$dest" || -L "$dest" ]];then
    [[ ! -L "$dest" ]] && cmp "$base/SHA256SUMS" "$dest/SHA256SUMS" || exit 1
    (cd "$dest" && sha256sum --quiet --check SHA256SUMS)
else
    mv -T "$base" "$dest"
fi
if [[ -e Builds/latest && ! -L Builds/latest ]];then
    echo 'Builds/latest exists and is not a symlink. Refusing to replace it.' >&2; exit 1
fi
ln -s "$name" "$work/latest"
mv -Tf "$work/latest" Builds/latest
echo "Saved $dest • $workspace workspace and $codecs codec tests. Run Builds/latest/bench-update.sh --self-test."
echo 'Keep the experimental container off USB media. The physical updater and phone sessions have not been tested.'
