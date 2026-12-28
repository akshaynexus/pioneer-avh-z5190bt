#!/usr/bin/env bash
# Download pinned Pioneer releases to their own directories and verify before retaining.
# Never executes programs from the archives or writes to any attached device.
set -euo pipefail
cd "$(dirname "$0")/.."
case ${1:-} in
    ''|--references) ;;
    *) echo "Usage: $0 [--references]" >&2;exit 2;;
esac
work=$(mktemp -d ./.avh-download.XXXXXXXX)
trap 'rm -rf -- "$work"' EXIT
drive='https://drive.usercontent.google.com/download?export=download&confirm=t&id='
check_file(){
    local actual
    actual=$(sha256sum < "$1")
    [[ ${actual%% *} == "$2" ]] || { echo "Unexpected SHA-256 for $1. No replacement made." >&2;exit 1; }
}
save(){
    local dst=$1 digest=$2 src=$3 name=${1##*/}
    if [[ -L "$dst" ]];then echo "Refusing symlink $dst" >&2;exit 1;fi
    if [[ -e "$dst" ]];then
        check_file "$dst" "$digest"
    else
        local temp="$work/$name"
        if [[ -n ${AVH_CACHE:-} && -f "$AVH_CACHE/$name" ]];then
            cp "$AVH_CACHE/$name" "$temp"
        elif [[ $src == zip:* ]];then
            unzip -p firmware/CVJ2791-G.zip "CVJ2791-G/${src#zip:}" > "$temp"
        else
            [[ ${AVH_STRICT_OFFLINE:-0} != 1 ]] || { echo "Offline archive missing $name" >&2; exit 1; }
            curl --fail --location --proto '=https' --retry 2 --max-time 600 "$src" -o "$temp"
        fi
        check_file "$temp" "$digest"
        mkdir -p "$(dirname "$dst")"
        # Atomic publication with no replacement of a concurrent download.
        ln "$temp" "$dst"
    fi
    echo "Verified $dst"
}
save firmware/CVJ2791-G.zip 9c94280499c7223950d667f884dcd0e849756c52cfc92c70b7f34c7ecb66d5ee "${drive}1246p2oDwQ2nRro4adGQwEUCdEX9iJ0M-"
save firmware/CVJ2791-G.avh f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269 zip:CVJ2791-G.avh
save firmware/CVJ2791-G.md5 bb891366d0c38971fd3ab23f7388fd6feb60c16e5b3fcaef073fecd8e9bebd8d zip:CVJ2791-G.md5
save firmware/Readme.txt e0aa5ee6609bafa6d59128a327e7c5740631a26d5c25719579b6bc6ca82a0ca6 zip:Readme.txt
(cd firmware && md5sum -c CVJ2791-G.md5)
save firmware/Pioneer-update-instructions.pdf 307e9a2c2ab922a3aea158146950fe70c6d030bb51ee172cc6e8ac909d4a4af9 https://pioneer-india.in/media/download-center/firmware/av-receiver-17-18-avh-firmware/AV-Receiver-17-18-firmware-Instructions.pdf
save analysis/Pioneer-AVH-Z5190BT-manual.pdf 543bd5be215a6181face9230979dc311f75c77fe76030b9c78e962bf7b983287 https://pioneer-india.in/media/download-center/z2190-5190-series-owner-manual.pdf
if [[ ${1:-} == --references ]];then
    save firmware/reference-only/AVH-Z9190BT-1.01.zip 12d1a891fc7e2334b1db35eedcf5a3b654f6cdfa00de4d8c828ba8a26bdfe3bb "${drive}1flXHIVufEGNkgmk2Xj-9sFDLL3BolZot"
    save firmware/reference-only/DMH-Z6350BT-3.06.reference ff54c23f0de20a6e82e94a8390aea19f0a1919fd59633ef58a50a03e72ce33fe "${drive}1hSPYRyG9D-OwuAxX0AlGwAcg0e6vVRz_"
    save firmware/reference-only/SPH-DA77DAB-1.1.08.zip ee9be5e5a893dd176f0dfed58cc8376f0062ba5b19542e998e47e20131007d6d https://pioneer03.s3.amazonaws.com/firmware/SPH-DA77DAB_FW_Ver1108.zip
fi
echo 'No hardware was written. Confirm the India /XNID model and installed version before any stock update.'
