#!/usr/bin/env bash
# Produce a local-only rebuild kit for an already provisioned Linux toolchain.
# This archive contains Pioneer material. It stays in this workspace.
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:?Pass a new archive path relative to the source root}
[[ ! -e $out && ! -L $out ]] || { echo "Archive already exists: $out" >&2;exit 1; }
work=$(mktemp -d ./.avh-inputs.XXXXXXXX)
trap 'rm -rf -- "$work"' EXIT
root="$work/offline"
mkdir -p "$root/cache"
cp firmware/CVJ2791-G.zip firmware/Pioneer-update-instructions.pdf analysis/Pioneer-AVH-Z5190BT-manual.pdf "$root/cache/"
while read -r digest name;do
    [[ -f $root/cache/$name ]] || cp "drivers/sources/$name" "$root/cache/"
    (cd "$root/cache" && printf '%s  %s\n' "$digest" "$name" | sha256sum --quiet --check)
done < <(cat drivers/SHA256SUMS drivers/VIRTUAL-SHA256SUMS)
while read -r name version url hash;do
    key=${url##*/}
    if [[ -n ${AVH_CACHE:-} && -f $AVH_CACHE/$key ]];then
        src="$AVH_CACHE/$key"
    elif [[ -f out/downloads/$key ]];then
        src="out/downloads/$key"
    else
        echo "Missing $key. Run tools/get-tools.sh or provide AVH_CACHE." >&2;exit 1
    fi
    cp "$src" "$root/cache/$key"
    (cd "$root/cache" && printf '%s  %s\n' "$hash" "$key" | sha256sum --quiet --check)
done < <(cat tools/packages.txt tools/qemu-packages.txt)
if [[ -d offline/vendor && -f offline/SHA256SUMS ]];then
    (cd offline && sha256sum --quiet -c SHA256SUMS)
    cp -a offline/vendor "$root/vendor"
else
    cargo vendor --locked --versioned-dirs --sync third_party/livi/Cargo.toml "$root/vendor" \
        > "$work/config" 2> "$work/vendor.log" || { tail -15 "$work/vendor.log" >&2;exit 1; }
fi
(
    cd "$root"
    LC_ALL=C find cache vendor -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum > SHA256SUMS
    sha256sum --quiet -c SHA256SUMS
)
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime=@1542223442 --format=gnu -C "$work" -cf - offline \
    | zstd -T"${JOBS:-$(nproc)}" --quiet -3 -o "$work/inputs.tar.zst"
zstd -tq "$work/inputs.tar.zst"
ln "$work/inputs.tar.zst" "$out"
echo "Saved $out for a local rebuild."
