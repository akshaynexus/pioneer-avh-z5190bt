#!/usr/bin/env bash
# The same allow-list feeds the build fingerprint and the editable source zip.
set -euo pipefail
unset CDPATH GLOBIGNORE ZIP ZIPOPT UNZIP UNZIPOPT
cd "$(dirname "$0")/.."
export LC_ALL=C TZ=UTC
shopt -u nocasematch nocaseglob
fail(){ echo "$*" >&2; exit 1; }
[[ $# == 1 ]] || fail "Expected a fresh source zip path, --list or --digest."

# find does not follow links, but the shell traverses the fixed parents of
# globs and explicit vendor paths before find sees them.
for dir in tools tools/real-adapter drivers drivers/aic8800 third_party third_party/livi third_party/livi/iap2-mfi; do
    [[ -d $dir && ! -L $dir ]] || fail "Missing or linked source directory: $dir"
done
trees=(docs drivers/lts src controls state radio-check panel prototype audio receiver wireless viewer progress fixtures linux-dap
    third_party/{material,bluez,libm,musl} third_party/livi/{src,sdp,iap2-mfi/src})
files=(drivers/aic8800/{aic-modeswitch.c,firmware.list,avh-wifi-setup.sh,avh-wireless.json,S75avh-wifi,build.sh,README.md,linux-3.14-usb.patch,mock-usb.c,sizes.py,test-runtime.py,verify.py,vexpress.sh,unit-abi.config,unit-abi.patch,usbip-quiet.patch,unit_abi.c}
    tools/real-adapter/{README.md,aap-host.c,aap-media.c,attach.c,bluetooth.py,bridge.c,build.sh,init,relay.c,run.sh,screen.c,screen.h}
    .gitignore AGENTS.md Cargo.toml Cargo.lock README.md CHANGELOG.md todo.md build.sh
    tools/benchmark-report.py tools/test-benchmark-report.py tools/alignment-check.c tools/pairing-check.c tools/phone-volume-check.c tools/prefs-check.c tools/kernel-workload.c tools/stream-sink.c drivers/S60material drivers/COPYING third_party/livi/{NOTICE,LICENSE,Cargo.toml,Cargo.lock,iap2-mfi/Cargo.toml})
for path in "${trees[@]}"; do
    [[ -d $path && ! -L $path ]] || fail "Missing or linked source directory: $path"
done
for path in "${files[@]}"; do
    [[ -f $path && ! -L $path ]] || fail "Missing or linked source file: $path"
done
for path in tools/controller-window.c tools/firmware-vm.c tools/vm-bench.h tools/vm-bluetooth.h tools/vm-projection.h tools/vm-profile.h tools/*.rs tools/*.sh tools/*.mk tools/*.txt drivers/*.sh drivers/*.mk drivers/*.txt drivers/*SHA256SUMS; do
    if [[ -f $path && ! -L $path ]]; then files+=("$path"); fi
done

# The gallery may be absent or incomplete. If details are present, validate
# the whole catalog before accepting any of its IDs as image names.
declare -A native_details=()
if [[ ! -L docs/native && ! -L docs/native/details && -d docs/native/details ]]; then
    [[ -f state/pages.json && ! -L state/pages.json ]] || fail "Missing or linked page catalog."
    ids=$(jq -ers '
        if length != 1 or (.[0] | type != "array") or any(.[0][]; .sections | type != "array")
        then error("invalid page catalog") else [.[0][].sections[].id] end
        | if length == 65 and (unique | length == 65)
             and all(.[]; type == "string" and test("\\A[a-z][a-z0-9_]*\\z"))
          then .[] else error("expected 65 unique, safe section IDs") end
    ' state/pages.json)
    while IFS= read -r id; do native_details["$id"]=1; done <<< "$ids"
    native_details[home-with-clock]=1
fi

# Export source formats only. Keep data exceptions narrow: e.g. the public
# settings fixture is not permission to ship arbitrary user JSON exports.
select_files(){
    local path name
    while IFS= read -r -d '' path; do
        # zip -@ takes one path per line. Backslashes also change how paths
        # are interpreted on extraction by some clients.
        [[ $path != *[[:cntrl:]]* && $path != *\\* ]] || fail "Unsafe source path."
        name=${path##*/}
        case ${name,,} in
            .gitignore|.keep) ;;
            .*|*.env|*.env.*|*.log.*|*.local.*|*.private.*|*.secret.*|*.key.*|*.pem.*|\
            env.*|local.*|credential.*|credentials.*|secret.*|secrets.*|password*|token.*|tokens.*|\
            *credential*.txt|*secret*.txt|*token*.txt|*password*.txt|*api[-_]key*.txt|\
            debug.txt|*.dump.txt|*.avh.*|*.candidate.*|\
            id_rsa*|id_ed25519*|home.override*|home-override*|home_override*) continue ;;
        esac
        case "$path" in
            docs/native/*.png)
                case ${path#docs/native/} in
                    home.png|equalizer.png|subwoofer.png|display.png|settings.png|spatial.png|atmos.png) ;;
                    details/*.png)
                        [[ $path =~ ^docs/native/details/([a-z0-9_-]+)\.png$ ]] || continue
                        [[ ${native_details[${BASH_REMATCH[1]}]:-} ]] || continue ;;
                    *) continue ;;
                esac ;;
            drivers/lts/guest-init|drivers/lts/avh.config|drivers/lts/board/*.dts|drivers/lts/board/*.dtsi|drivers/lts/*.patch|drivers/lts/*/Kbuild|\
            drivers/lts/port-report.py|drivers/lts/test-port-report.py|\
            drivers/lts/*/Kconfig|drivers/lts/*/Makefile|drivers/aic8800/firmware.list|drivers/aic8800/S75avh-wifi|\
            drivers/aic8800/linux-3.14-usb.patch|drivers/aic8800/unit-abi.config|drivers/aic8800/unit-abi.patch|drivers/aic8800/usbip-quiet.patch|tools/real-adapter/init|tools/real-adapter/bluetooth.py|drivers/aic8800/avh-wireless.json|drivers/aic8800/*.py|tools/benchmark-report.py|tools/test-benchmark-report.py|\
            .gitignore|linux-dap/Makefile|fixtures/avh-settings.json|fixtures/android-board.example.json|\
            fixtures/*-sysfs/*/.keep|fixtures/sample-sysfs/*/device|fixtures/sample-sysfs/*/vendor|\
            fixtures/openjoc/timestamps.ec3|fixtures/openjoc/left.ec3|fixtures/openjoc/right.ec3|state/pages.json|state/coverage.json|\
            docs/receiver/*.png|docs/screenshots/*.png|third_party/material/*.ttf|\
            third_party/material/*.woff2|third_party/livi/sdp/*.xml|\
            *.rs|*.c|*.h|*.S|*.ld|*.sh|*.mk|*.toml|Cargo.lock|*/Cargo.lock|*.js|*.cjs|*.css|*.html.in|\
            *.md|*.txt|*/LICENSE|*/COPYING|*/COPYING.LIB|*/NOTICE|*/COPYRIGHT|*/AUTHORS|\
            *SHA256SUMS|drivers/S60material) ;;
            *) continue ;;
        esac
        printf '%s\0' "$path"
    done
}
list(){
    find "${trees[@]}" "${files[@]}" -type d \( -name '.*' -o -iname target -o -iname node_modules \
        -o -iname out -o -iname builds -o -iname offline -o -iname firmware \
        -o -iname analysis -o -iname private -o -iname credentials -o -iname secrets \
        -o -iname build -o -iname dist -o -iname logs -o -iname __pycache__ \) -prune -o \
        -type f -print0 | select_files | sort -zu
}

# Finish validation before emitting any names, digest or archive. Stage the
# archive beside its destination so a no-clobber hard link can publish it.
case $1 in
    --list|--digest) parent=${TMPDIR:-/tmp} ;;
    *)
        [[ ! -e $1 && ! -L $1 ]] || fail "Archive exists: $1"
        out=$(realpath -m -- "$1")
        parent=$(dirname -- "$out")
        ;;
esac
work=$(mktemp -d "$parent/.avh-source.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
list > "$work/list"
case $1 in
    --list) cat "$work/list"; exit ;;
    --digest)
        digest=$(xargs -0 sha256sum < "$work/list" | sha256sum)
        echo "${digest%% *}"
        exit ;;
esac
root="$work/Pioneer firmware"
mkdir "$root"
xargs -0 cp -pP --parents -t "$root" < "$work/list"
(
    cd "$work"
    while IFS= read -r -d '' path; do
        [[ -f "Pioneer firmware/$path" && ! -L "Pioneer firmware/$path" ]] || fail "Invalid staged source."
        printf 'Pioneer firmware/%s\n' "$path"
    done < list > entries
    find 'Pioneer firmware' -type f -exec touch --date=@1542223442 {} +
    zip -q -X -MM -nw source.zip -@ < entries
    unzip -tq source.zip
)
ln -T -- "$work/source.zip" "$out"
