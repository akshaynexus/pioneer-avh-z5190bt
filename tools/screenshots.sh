#!/usr/bin/env bash
# Maintain only the specifically named documentation captures. The untouched
# Pioneer references are separate and never produced by the simulator.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ $# -eq 1 && ( $1 == --check || $1 == --update ) ]] || {
    echo 'Usage: tools/screenshots.sh --check | --update' >&2
    exit 2
}
mode=$1
dest=docs/screenshots
(cd "$dest/pioneer" && sha256sum --quiet -c SHA256SUMS)
publish() {
    local from=$1 to=$2
    [[ -s $from && -f $from && ! -L $from && ! -L $to ]]
    [[ $(file -b "$from") == "PNG image data, 840 x 480,"* ]]
    if [[ $mode == --update ]];then
        if ! cmp -s "$from" "$to";then
            install -Dm644 "$from" "$to"
        fi
    else
        cmp "$from" "$to"
    fi
}
for name in home settings information sound presets equalizer subwoofer display spatial atmos stereo formats theme;do
    publish "out/boot/$name.png" "$dest/material/$name.png"
done
publish out/panel/bands.png "$dest/panel/bands.png"
for name in keys brightness guide profiles distances filters touch timing;do
    publish "out/panel/settings/$name.png" "$dest/panel/$name.png"
done
echo 'Checked 3 Pioneer references, 13 live guest captures and 9 panel renders.'
