#!/usr/bin/env bash
# Run inside drivers/sources. The two builds may request the Linux file together.
set -euo pipefail
url=$1
file=${url##*/}
(
    flock -x 9
    if [[ ! -f "$file" ]];then
        part=$(mktemp "./.$file.XXXXXXXX")
        trap 'rm -f -- "$part"' EXIT
        if [[ -n ${AVH_CACHE:-} && -f "$AVH_CACHE/$file" ]];then
            cp "$AVH_CACHE/$file" "$part"
        else
            [[ ${AVH_STRICT_OFFLINE:-0} != 1 ]] || { echo "Offline archive missing $file" >&2; exit 1; }
            # The pinned Linux archive is 78 MB. A slow, healthy transfer
            # can take longer than eight minutes. Bound stalled reads separately.
            curl --fail --show-error --silent --location --proto '=https' \
                --connect-timeout 30 --speed-limit 1024 --speed-time 90 \
                --max-time 1800 --retry 2 "$url" -o "$part"
        fi
        hash=$(awk -v f="$file" '$2 == f {print $1;exit}' ../SHA256SUMS ../VIRTUAL-SHA256SUMS ../lts/SHA256SUMS)
        test -n "$hash"
        printf '%s  %s\n' "$hash" "$part" | sha256sum -c -
        mv -- "$part" "$file"
    fi
) 9>".${file}.lock"
