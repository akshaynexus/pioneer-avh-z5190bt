#!/usr/bin/env bash
# Local copies for the pinned x86_64 Arch development environment. Never calls pacman.
set -euo pipefail
cd "$(dirname "$0")"
if [[ $(uname -m) != x86_64 || $(uname -s) != Linux ]]; then
    echo 'These packages require x86_64 Linux. See docs/BUILD.md.' >&2
    exit 1
fi
case ${1:-} in
    '') lists=(packages.txt qemu-packages.txt);;
    --inspect-only) lists=(packages.txt);;
    *) echo "Usage: $0 [--inspect-only]" >&2; exit 2;;
esac
work=$(mktemp -d /tmp/avh-tools.XXXXXXXX)
trap 'rm -rf -- "$work"' EXIT
mkdir -p "$work/root"
for list in "${lists[@]}"; do
    while read -r name version url digest; do
        file=${url##*/}
        src="$work/$file"
        if [[ -n ${AVH_CACHE:-} && -f $AVH_CACHE/$file ]];then
            src="$AVH_CACHE/$file"
        elif [[ -f ../out/downloads/$file ]];then
            src="../out/downloads/$file"
        else
            [[ ${AVH_STRICT_OFFLINE:-0} != 1 ]] || { echo "Offline archive missing $file" >&2;exit 1; }
            fallback="https://archive.archlinux.org/packages/${name:0:1}/$name/$file"
            fetch=(curl -fsSL --proto '=https' --retry 2 --max-time 300 -o "$src")
            "${fetch[@]}" "$url" || "${fetch[@]}" "$fallback"
        fi
        actual=$(sha256sum < "$src")
        if [[ ${actual%% *} != "$digest" ]];then
            echo "SHA-256 failed for $name $version. Nothing installed." >&2;exit 1
        fi
        if [[ $src == "$work/$file" ]];then
            mkdir -p ../out/downloads
            install -m 644 "$src" "../out/downloads/$file"
        fi
        bsdtar -C "$work/root" -xf "$src" usr
        echo "Checked $name $version"
    done < "$list"
done
install_local(){
    local source="$work/root/usr/$1" dest=$2 mode=755
    if [[ "$dest" == *.LICENSE ]]; then mode=644; fi
    if [[ -e "$dest" || -L "$dest" ]];then
        cmp -s "$source" "$dest" || { echo "Existing tool differs at $PWD/$dest" >&2;exit 1; }
    else
        install -D -m "$mode" "$source" "$dest"
    fi
}
for exe in binwalk mksquashfs unsquashfs; do install_local "bin/$exe" "bin/$exe";done
install_local share/licenses/binwalk/LICENSE bin/binwalk.LICENSE
install_local lib/libunicorn.so.2 lib/libunicorn.so.2
if [[ ! -e lib/libunicorn.so ]]; then ln -s libunicorn.so.2 lib/libunicorn.so;fi
cmp lib/libunicorn.so.2 lib/libunicorn.so
bin/unsquashfs -version |head -n1 || [[ $? -eq 1 ]]
bin/binwalk --version
if [[ ${#lists[@]} -gt 1 ]];then
    install_local bin/qemu-system-arm qemu/qemu-system-arm
    for lib in libdaxctl.so.1 libfdt.so.1 libibverbs.so.1 librdmacm.so.1 libslirp.so.0 libvdeplug.so.3 libxdp.so.1;do
        install_local "lib/$lib" "qemu/lib/$lib"
    done
    LD_LIBRARY_PATH=$PWD/qemu/lib qemu/qemu-system-arm --version
fi
