#!/usr/bin/env bash
# Local copies for the pinned x86_64 Arch development environment. Never calls pacman.
set -euo pipefail
cd "$(dirname "$0")"
if [[ $(uname -s) == Darwin ]]; then
    brew_prefix=/opt/homebrew
    if command -v brew >/dev/null 2>&1; then brew_prefix=$(brew --prefix); fi
    missing=()
    for formula in unicorn squashfs binwalk; do
        [[ -d $brew_prefix/opt/$formula ]] || missing+=("$formula")
    done
    if (( ${#missing[@]} )); then
        echo "Install macOS build tools first: brew install ${missing[*]}" >&2
        exit 1
    fi
    install_local_brew(){
        local source=$1 dest=$2
        mkdir -p "$(dirname "$dest")"
        if [[ -e $dest || -L $dest ]]; then
            [[ $(readlink "$dest" || true) == "$source" ]] ||
                { echo "Existing tool differs at $PWD/$dest" >&2; exit 1; }
        else
            ln -s "$source" "$dest"
        fi
    }
    install_local_brew "$brew_prefix/opt/squashfs/bin/unsquashfs" bin/unsquashfs
    install_local_brew "$brew_prefix/opt/squashfs/bin/mksquashfs" bin/mksquashfs
    install_local_brew "$brew_prefix/opt/binwalk/bin/binwalk" bin/binwalk
    install_local_brew "$brew_prefix/opt/unicorn/lib/libunicorn.2.dylib" lib/libunicorn.dylib
    # Scripts check for libunicorn.so on all hosts; on macOS it is a dylib.
    install_local_brew "$brew_prefix/opt/unicorn/lib/libunicorn.2.dylib" lib/libunicorn.so
    bin/unsquashfs -version | head -n1 || [[ $? -eq 1 ]]
    bin/binwalk --version
    if [[ -x $brew_prefix/opt/qemu/bin/qemu-system-arm ]]; then
        install_local_brew "$brew_prefix/opt/qemu/bin/qemu-system-arm" qemu/qemu-system-arm
        qemu/qemu-system-arm --version | head -n1
    fi
    exit 0
fi
if [[ $(uname -m) != x86_64 || $(uname -s) != Linux ]]; then
    echo 'These packages require x86_64 Linux. See docs/BUILD.md.' >&2
    exit 1
fi
case ${1:-} in
    '') lists=(packages.txt qemu-packages.txt);;
    --inspect-only) lists=(packages.txt);;
    --unicorn-only) lists=(packages.txt);;
    *) echo "Usage: $0 [--inspect-only|--unicorn-only]" >&2; exit 2;;
esac
work=$(mktemp -d "${TMPDIR:-/tmp}/avh-tools.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
mkdir -p "$work/root"
for list in "${lists[@]}"; do
    while read -r name version url digest; do
        if [[ ${1:-} == --unicorn-only && $name != unicorn ]];then continue;fi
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
    if [[ "$dest" == *.LICENSE || "$dest" == *.h ]]; then mode=644; fi
    if [[ -e "$dest" || -L "$dest" ]];then
        cmp -s "$source" "$dest" || { echo "Existing tool differs at $PWD/$dest" >&2;exit 1; }
    else
        install -D -m "$mode" "$source" "$dest"
    fi
}
install_local lib/libunicorn.so.2 lib/libunicorn.so.2
if [[ ! -e lib/libunicorn.so ]]; then ln -s libunicorn.so.2 lib/libunicorn.so;fi
cmp lib/libunicorn.so.2 lib/libunicorn.so
# Keep the VM headers and runtime from the same verified package.
# Install the top-level header last so an interrupted setup can resume.
for header in "$work"/root/usr/include/unicorn/*.h;do
    [[ ${header##*/} == unicorn.h ]] && continue
    install_local "include/unicorn/${header##*/}" "include/unicorn/${header##*/}"
done
install_local include/unicorn/unicorn.h include/unicorn/unicorn.h
if [[ ${1:-} == --unicorn-only ]];then exit 0;fi
for exe in binwalk mksquashfs unsquashfs; do install_local "bin/$exe" "bin/$exe";done
install_local share/licenses/binwalk/LICENSE bin/binwalk.LICENSE
bin/unsquashfs -version |head -n1 || [[ $? -eq 1 ]]
bin/binwalk --version
if [[ ${#lists[@]} -gt 1 ]];then
    install_local bin/qemu-system-arm qemu/qemu-system-arm
    for lib in libdaxctl.so.1 libfdt.so.1 libibverbs.so.1 librdmacm.so.1 libslirp.so.0 libvdeplug.so.3 libxdp.so.1;do
        install_local "lib/$lib" "qemu/lib/$lib"
    done
    LD_LIBRARY_PATH=$PWD/qemu/lib qemu/qemu-system-arm --version
fi
