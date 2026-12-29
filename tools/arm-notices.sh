#!/usr/bin/env bash
# Both ARM packagers pass an existing private staging directory.
set -euo pipefail
unset CDPATH
export LC_ALL=C
umask 022
fail(){ echo "$*" >&2; exit 1; }

[[ $# == 1 && -d $1 && ! -L $1 ]] || fail "Expected a kit staging directory."
kit=$(realpath -e -- "$1")
[[ $kit != / && $kit -ef $1 && $kit == "$(realpath -ms -- "$1")" ]] ||
    fail "Invalid or linked kit path."
cd "$(dirname "$0")/.."
# A fresh directory prevents overwrites and symlinks inside a previous copy.
mkdir -- "$kit/licenses"

copy_notice() {
    local src=$1 dest=$2
    [[ -f "$src" && -s "$src" && ! -L "$src" && ! -x "$src" ]] ||
        fail "Missing or invalid license notice: $src"
    install -Dm644 -- "$src" "$kit/licenses/$dest"
}
for dir in third_party third_party/{material,libm} docs docs/arm-notices; do
    [[ -d "$dir" && ! -L "$dir" ]] || fail "Missing or invalid notice directory: $dir"
done
for notice in LICENSE OFL.txt SOURCES.md; do
    copy_notice "third_party/material/$notice" "$notice"
done
copy_notice third_party/libm/LICENSE.txt libm.txt
arm_notices=(
    README.md ab_glyph-LICENSE.txt ab_glyph_rasterizer-header.txt arrayref-LICENSE.txt
    arrayvec-LICENSE-{APACHE,MIT}.txt bytemuck-LICENSE-{APACHE,MIT,ZLIB}.txt
    cfg-if-LICENSE-MIT.txt compiler-builtins-LICENSE.txt core_arch-LICENSE-MIT.txt
    core_maths-LICENSE.txt core_simd-LICENSE-MIT.txt libm-headers.txt
    linked_list_allocator-LICENSE-{APACHE,MIT}.txt log-LICENSE-MIT.txt
    memchr-{COPYING,LICENSE-MIT,UNLICENSE}.txt rust-{Apache-2.0,MIT,Unicode-3.0}.txt
    serde-LICENSE-{APACHE,MIT}.txt spin-LICENSE.txt strict-num-LICENSE.txt
    tiny-skia-LICENSE.txt ttf-parser-LICENSE-MIT.txt unicode-ident-LICENSE-UNICODE.txt
)
for notice in "${arm_notices[@]}"; do
    copy_notice "docs/arm-notices/$notice" "arm-notices/$notice"
done
# The source archive also includes docs. Reject unexpected files before archiving.
diff --no-dereference -qr docs/arm-notices "$kit/licenses/arm-notices" ||
    fail "ARM notices differ from the reviewed package list."
