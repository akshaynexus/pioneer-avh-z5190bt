#!/usr/bin/env bash
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
lib=$here/../../../tools/lib
avh=$here/../../../firmware/CVJ2791-G.avh
work=$1
module=$2/lib/modules/3.14.19/extra/iscdrv.ko
echo "7660cb4b4c06490c5061d3660672db5953855a62a07d7f0b8e061036832e8a04  $module" | sha256sum -c --quiet -
echo "02cbd0021f042df55e7d9a66e7fa3e76b78514612753aec7a4e24c8bfec2ba8a  $2/usr/lib/libisc.so" | sha256sum -c --quiet -
echo "7e98cd6bf34e2b92b40ee8f96555a011881133ad0251c4d741f3c5d66af8f705  $2/usr/bin/funcmng" | sha256sum -c --quiet -
echo "f7521771fb45afd11c3946a9b3b986ffff5370c744b855c255f7bd9068af0269  $avh" | sha256sum -c --quiet -
ld.lld -m armelf -T "$here/reference.ld" --unresolved-symbols=ignore-all -o "$work/stock.elf" "$module"
llvm-objcopy --dump-section ".text=$work/text" "$work/stock.elf" "$work/stock.copy"
rustc --edition 2021 -Dwarnings -L "$lib" "$here/reference.rs" -o "$work/reference"
LD_LIBRARY_PATH="$lib" "$work/reference" "$work/text" "$work/table.bin" "$2/usr/bin/funcmng" "$avh" "$work/boot-table.bin" > "$work/vectors.h"
echo AVH-ISC-FUNCMNG-PASS
echo AVH-ISC-CONTROLLER-BOOT-PASS
cc -std=c11 -Wall -Wextra -Werror -O2 "$here/table-test.c" -o "$work/table-test"
"$work/table-test" "$work/table.bin" "$work/boot-table.bin"
echo AVH-ISC-REFERENCE-PASS
