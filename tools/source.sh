#!/usr/bin/env bash
# The same allow-list feeds the build fingerprint and the editable source zip.
set -euo pipefail
cd "$(dirname "$0")/.."
export LC_ALL=C TZ=UTC
parts=(.gitignore Cargo.toml Cargo.lock README.md CHANGELOG.md build.sh docs
    src controls state radio-check panel prototype audio receiver wireless viewer fixtures
    tools/*.rs tools/*.sh tools/*.mk tools/*.txt
    drivers/S60material drivers/*.sh drivers/*.mk drivers/*.txt drivers/COPYING drivers/*SHA256SUMS
    third_party/{material,bluez,libm,musl} third_party/livi/{src,sdp,NOTICE,LICENSE,Cargo.toml,Cargo.lock}
    third_party/livi/iap2-mfi/{src,Cargo.toml})
# Include the documented comparison images. Keep compiled binaries, firmware,
# private captures, customer settings, keys and nested target trees out.
list(){
    find "${parts[@]}" \( -name .git -o -name target -o -name node_modules -o -name .env \) -prune -o -type f -print0 | sort -zu
}
if [[ ${1:-} == --list ]];then
    list
    exit
fi
if [[ ${1:-} == --digest ]];then
    list | xargs -0 sha256sum | sha256sum | cut -d' ' -f1
    exit
fi
out=${1:?Expected a fresh source zip path or --digest}
[[ ! -e $out && ! -L $out ]] || { echo "Archive exists: $out" >&2;exit 1; }
out=$(realpath -m "$out")
work=$(mktemp -d /tmp/avh-source.XXXXXXXX)
trap 'rm -rf -- "$work"' EXIT
root="$work/Pioneer firmware"
mkdir -p "$root"
list | xargs -0 cp -p --parents -t "$root"
(
    cd "$work"
    find 'Pioneer firmware' -type f -exec touch --date=@1542223442 {} +
    find 'Pioneer firmware' -type f -print | sort | zip -q -X "$out" -@
)
unzip -tq "$out"
