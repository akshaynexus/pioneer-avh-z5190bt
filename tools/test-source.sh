#!/usr/bin/env bash
# Exercise the exporter in a private, Git-free tree with an independent manifest.
set -euo pipefail
unset CDPATH ZIP ZIPOPT UNZIP UNZIPOPT ZIPINFO ZIPINFOOPT
export LC_ALL=C TZ=UTC
work=$(mktemp -d "${TMPDIR:-/tmp}/avh-source-test.XXXXXXXX")
work=$(realpath "$work")
trap 'rm -rf -- "$work"' EXIT
root="$work/project with spaces"
mkdir -p "$root/tools"
cp "$(dirname "$0")/source.sh" "$root/tools/"
cd "$root"

public=(.gitignore AGENTS.md Cargo.toml Cargo.lock README.md CHANGELOG.md todo.md build.sh
    "docs/guide with spaces [1].md" docs/receiver/settings/theme.png docs/screenshots/pioneer/home.png
    docs/licenses/NOTICE.txt src/main.rs controls/src/lib.rs state/{pages,coverage}.json
    radio-check/src/main.rs panel/src/home/mod.rs panel/port/avh811/task.S prototype/panel.html.in progress/{Cargo.toml,src/main.rs}
    panel/src/home/native_tone.rs panel/port/avh811/tone.h
    audio/src/main.rs receiver/platform/profiles.rs wireless/src/boot.rs viewer/src/main.rs
    linux-dap/{Makefile,avh_arm_crt.S,avh_arm_glibc219.ld,avh_dap_alsa.c,avh_audio_status.h}
    linux-dap/{avh-export.sh,avh_diag.h,avh_diag_linux.h,test-export.sh,test_diag.c}
    linux-dap/{avh_prefsd.c,avh-prefs-init.sh,avh_prefs_protocol.h,avh_prefs_socket.h,test-prefs.sh,test_prefs.c}
    state/src/prefs.rs panel/src/home/native_prefs.rs panel/port/avh811/prefs.h tools/{native_prefs.rs,prefs-check.sh}
    fixtures/{avh-settings,android-board.example}.json fixtures/empty-sysfs/class/net/.keep
    fixtures/sample-sysfs/bus/sdio/devices/mmc1:0001:1/vendor fixtures/openjoc/{timestamps,left,right}.ec3
    tools/benchmark-report.py tools/test-benchmark-report.py tools/{bench-jobs.sh,test-bench-jobs.sh,compare-kernels.sh,compare-panels.sh,compare-controller.sh,compare-wireless.sh,compare-all.sh}
    tools/{probe.rs,vm-profile.h,vm-bench.h,vm-bluetooth.h,vm-projection.h,build.mk,packages.txt,test-source.sh,alignment-check.c,pairing-check.c,phone-volume-check.c,prefs-check.c,kernel-workload.c,stream-sink.c}
    drivers/lts/{build.sh,jobs.sh,guest-init,wireless-init.sh,avh.config,usb-only.patch,usb/Makefile,board/Kbuild,board/Kconfig}
    drivers/lts/{port-report.py,test-port-report.py}
    drivers/lts/board/{avh-vexpress-v2p-ca9.dts,gerda-linux6.dtsi,gerda-boot-vm.dtsi,gerda-machine.c,check-guest.sh,vm.sh}
    drivers/lts/board/{gerda-controls.c,gerda-controls.h} drivers/lts/usb/{panasonic_shared.h,shared-test.c}
    drivers/lts/{board/gerda-policy.h,board/gerda-policy.patch,board/smsc911x-gerda.patch,board/smsc911x-vm.patch,i2c/mn-control.patch,usb/udc-release.patch}
    drivers/lts/projection/{Cargo.toml,Cargo.lock,prepare.sh,prepare-cp.sh,src/main.rs,src/cp.rs,src/cp_wired.rs,vexpress.h,video/sink.c,video/reference.rs,audio/avh-phone-audio.c}
    drivers/lts/{isc/com-test.c,vpu/avc-moving.h,vpu/software-check.h}
    panel/src/surface/mapped.rs state/src/projection_input.rs receiver/platform/video_map.rs receiver/src/{projection,adapter}.rs
    drivers/aic8800/{aic-modeswitch.c,firmware.list,avh-wifi-setup.sh,avh-wireless.json,S75avh-wifi,build.sh,README.md,linux-3.14-usb.patch,mock-usb.c,sizes.py,test-runtime.py,verify.py,vexpress.sh,unit-abi.config,unit-abi.patch,usbip-quiet.patch,unit_abi.c}
    tools/real-adapter/{README.md,aap-host.c,aap-media.c,attach.c,bluetooth.py,bridge.c,build.sh,init,relay.c,run.sh,screen.c,screen.h}
    drivers/{S60material,COPYING,SHA256SUMS,bluez.mk,build-reference.sh,LAB.txt}
    third_party/material/{symbols.ttf,roboto-400.woff2} third_party/bluez/COPYING.LIB
    third_party/libm/LICENSE.txt third_party/musl/COPYRIGHT
    third_party/livi/{src/lib.rs,sdp/AA.xml,NOTICE,LICENSE,Cargo.toml,Cargo.lock}
    third_party/livi/iap2-mfi/{src/lib.rs,Cargo.toml})
private=(drivers/aic8800/{avh-wireless.local.json,avh-wireless.private.json,settings.json,out/verification.txt}
    drivers/lts/{kernel.ko,lab.cpio.gz,board/debug.log} drivers/sources/LIVI/README.md
    drivers/lts/projection/{receiver.pem,receiver.key,phone-ca.pem,mfi.sock,pioneer-mfi.json,pairings.json,identity.json,main.rgb565}
    settings.json board.json avh-profile-1.json wallpaper.rgb headunit.html
    tools/include/unicorn/{unicorn.h,arm.h} tools/lib/libunicorn.so.2
    linux-dap/{build/arm/scratch.c,libavh_dap.so,avh-dap-ctl,test_dap}
    docs/{.env,.env.local,qa.key,qa.pem,qa.log,qa.avh,qa.candidate,qa.zip} panel/qa.rgba
    docs/nested/{.ENV.PROD,app.Env,app.env.toml,.envrc,.netrc,.git-credentials,credentials.TXT}
    docs/nested/{API_KEY.txt,client_secret.txt,auth-token.txt,debug.txt,controller.dump.txt}
    docs/nested/{id_rsa,id_ed25519,secret.P12,secret.PFX,private.KEY,CERT.PEM,LICENSE.key}
    docs/nested/{image.AVH,stock.CANDIDATE,chip.BIN,flash.dump,disk.IMG,root.squashfs}
    panel/src/{debug.LOG,debug.log.1,debug.LOG.txt,frame.RGBA,wallpaper.RGB,board.JSON}
    panel/src/{app.ko,app.o,app.elf,app.su,archive.ZIP,offline.tar.zst,boot.cpio.gz}
    fixtures/{AVH-SETTINGS.JSON,avh-settings-2.json,avh-profile.json,profile.json,settings.json}
    src/{.cargo/config.toml,.ssh/config,.git/config,TaRgEt/build.rs,node_modules/index.js}
    tools/generated.sh/note.txt docs/home/.config/client.toml
    docs/{out,Builds,offline,firmware,analysis,.avh-inputs.tmp,private,logs}/note.txt
    tools/{home.override.sh,HOME-OVERRIDE.txt,local.env.sh} drivers/debug.log.txt
    third_party/livi/src/target/generated.rs third_party/material/.env.png)
for path in "${public[@]}" "${private[@]}"; do
    mkdir -p "$(dirname "$path")"
    printf 'test file %s\n' "$path" > "$path"
done
ln -s ../settings.json docs/linked.txt
ln -s private docs/linked-dir
public+=(tools/source.sh)
check_list(){
    printf '%s\0' "${public[@]}" | sort -z > "$work/expected"
    tools/source.sh --list > "$work/actual"
    cmp "$work/expected" "$work/actual"
}

# Test absent, partial and complete native galleries with synthetic IDs so
# an exporter hard-coding the current product catalog cannot pass.
jq -n '[{sections: [range(65) | {id: "page_\(.)"}]}]' > state/pages.json
check_list
mkdir -p docs/native/details/nested docs/native/other
unapproved=(docs/native/{capture,HOME,home-with-clock,page_0,other/home}.png
    docs/native/details/{page_65,Page_0,capture,nested/page_0,home,eq}.png
    docs/native/home.PNG docs/native/details/page_0.PNG docs/native/home.rgba)
private+=("${unapproved[@]}")
touch "${unapproved[@]}" docs/native/home.png docs/native/details/page_0.png
ln -s ../home.png docs/native/details/page_1.png
public+=(docs/native/home.png docs/native/details/page_0.png)
check_list
rm docs/native/details/page_1.png
gallery=(docs/native/{equalizer,subwoofer,display,settings,spatial,atmos}.png
    docs/native/details/{page_{1..64},home-with-clock}.png)
touch "${gallery[@]}"
public+=("${gallery[@]}")
check_list
digest=$(xargs -0 sha256sum < "$work/expected" | sha256sum | cut -d' ' -f1)
[[ $(tools/source.sh --digest) == "$digest" ]]
archive="$work/source copy.zip"
ZIPOPT=-0 tools/source.sh "$archive"
tr '\0' '\n' < "$work/expected" | sed 's|^|Pioneer firmware/|' > "$work/names"
unzip -Z1 "$archive" | cmp "$work/names" -
unzip -q "$archive" -d "$work"
(
    cd "$work/Pioneer firmware"
    [[ $(tools/source.sh --digest) == "$digest" ]]
    tools/source.sh "$work/rebuilt.zip"
)
cmp "$archive" "$work/rebuilt.zip"
echo changed >> docs/qa.log
[[ $(tools/source.sh --digest) == "$digest" ]]
echo changed >> src/main.rs
[[ $(tools/source.sh --digest) != "$digest" ]]

expect_failure(){
    if tools/source.sh "$1" > "$work/stdout" 2> "$work/stderr"; then
        echo "Expected source export to fail for $1" >&2
        exit 1
    fi
    [[ ! -s "$work/stdout" ]]
}
expect_failure "$archive"
cmp "$archive" "$work/rebuilt.zip"
mv state/pages.json "$work/catalog"
expect_failure --list
ln -s "$work/catalog" state/pages.json
expect_failure --digest
rm state/pages.json
for filter in '.[0].sections |= .[1:]' '.[0].sections[0].id = "page_1"' \
    '.[0].sections[0].id = "../capture"' '.[0].sections[0].id = "capture\n"' \
    '.[0].sections[0].id = "*"' '.[0].sections[0].id = null' '., .'; do
    jq "$filter" "$work/catalog" > state/pages.json
    expect_failure --list
done
printf 'invalid JSON\n' > state/pages.json
expect_failure "$work/invalid-catalog.zip"
[[ ! -e "$work/invalid-catalog.zip" ]]
mv "$work/catalog" state/pages.json
for path in $'docs/bad\nname.md' 'docs/back\slash.txt'; do
    touch "$path"
    expect_failure --list
    expect_failure --digest
    expect_failure "$work/invalid.zip"
    [[ ! -e "$work/invalid.zip" ]]
    rm -- "$path"
done
mv third_party/livi "$work/vendor"
ln -s "$work/vendor" third_party/livi
expect_failure --list
rm third_party/livi
mv "$work/vendor" third_party/livi
rm Cargo.lock
expect_failure --list
expect_failure --digest
expect_failure "$work/missing.zip"
[[ ! -e "$work/missing.zip" ]]
printf 'Source export OK: %d public files, %d private files excluded, reproducible ZIP.\n' \
    "${#public[@]}" "${#private[@]}"
