#!/usr/bin/env bash
# SPDX-License-Identifier: LGPL-2.1-or-later
set -euo pipefail
[[ $# == 2 ]] || { echo "Usage: $0 OUT_DIR WORK_DIR" >&2; exit 2; }
export LC_ALL=C
here=$(cd "$(dirname "$0")" && pwd)
source "$here/../../../parallel.sh"
mkdir -p "$1" "$2"
out=$(cd "$1" && pwd)
work=$(mktemp -d "$2/video.XXXXXXXX")
cache=${AVH_CACHE:-$2/cache}
mkdir -p "$cache"
cache=$(cd "$cache" && pwd)
cd "$work"

# Pin the bytes before extraction, including cached/offline inputs. Never
# publish an incomplete download to another concurrent build.
archive() (
    url=$1 hash=$2
    file="$cache/${url##*/}"
    if [[ ! -f "$file" ]]; then
        [[ ${AVH_STRICT_OFFLINE:-0} != 1 ]] || { echo "Offline archive missing $file" >&2; exit 1; }
        part=$(mktemp "$file.XXXXXXXX")
        trap 'rm -f -- "$part"' EXIT
        curl --fail --location --proto '=https' --silent --show-error \
            --connect-timeout 30 --max-time 600 --retry 2 "$url" -o "$part"
        printf '%s  %s\n' "$hash" "$part" | sha256sum --quiet -c -
        mv -- "$part" "$file"
    fi
    printf '%s  %s\n' "$hash" "$file" | sha256sum --quiet -c -
    tar xf "$file"
)
archive https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz \
    1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433
archive https://musl.libc.org/releases/musl-1.2.6.tar.gz \
    d585fd3b613c66151fc3249e8ed44f77020cb5e6c1e635a616d3f9f82460512a
archive https://github.com/llvm/llvm-project/releases/download/llvmorg-21.1.8/compiler-rt-21.1.8.src.tar.xz \
    dd54ae21aee1780fac59445b51ebff601ad016b31ac3a7de3b21126fd3ccb229

cc='clang --target=armv7-unknown-linux-musleabihf'
flags='-mcpu=cortex-a9 -mno-unaligned-access -mfpu=neon -mfloat-abi=hard -ffunction-sections -fdata-sections'
mkdir -p sys/lib builtins
avh_make -s -C musl-1.2.6 ARCH=arm AR=llvm-ar RANLIB=llvm-ranlib \
    CC="$cc $flags -Wno-unused-command-line-argument" \
    CFLAGS="-fno-stack-protector -fno-unwind-tables -fno-asynchronous-unwind-tables -fno-strict-aliasing" \
    DESTDIR=../sys prefix=/usr install-headers lib/{crt1.o,crti.o,crtn.o,libc.a,libm.a,libpthread.a} \
    >musl.log 2>&1 || { tail -50 musl.log >&2; exit 1; }
cp musl-1.2.6/lib/* sys/lib/
if [[ -n ${AVH_MUSL_SYSROOT:-} ]]; then
    mkdir -p "$AVH_MUSL_SYSROOT/usr"
    cp -R sys/usr/include "$AVH_MUSL_SYSROOT/usr/"
fi

# Only the EABI division, shift and float conversion routines are needed.
(
    cd builtins
    rt=../compiler-rt-21.1.8.src/lib/builtins
    $cc $flags --sysroot=../sys -O2 -ffreestanding -c "$here/eabi.c" \
        "$rt"/arm/{aeabi_div0.c,{aeabi_{,u}{i,l}divmod,{,u}divsi3,{,u}divmodsi4}.S} \
        "$rt"/{{,u}div{di3,moddi4},ashldi3,lshrdi3,ashrdi3,float{,un}di{df,sf},fix{,uns}{df,sf}di}.c
    llvm-ar rcs ../sys/lib/libbuiltins.a ./*.o
)
# Use the same static linker inputs for configure checks and the final tool.
cat >arm-ld <<'LINK'
#!/usr/bin/env bash
set -eu
exec clang --target=armv7-unknown-linux-musleabihf --sysroot=../sys -fuse-ld=lld -static -nostdlib \
    -Wl,--gc-sections -Wl,--build-id=none -L../sys/lib ../sys/lib/crt1.o ../sys/lib/crti.o "$@" \
    -Wl,--start-group -lc -lbuiltins -Wl,--end-group ../sys/lib/crtn.o
LINK
chmod +x arm-ld
cd ffmpeg-9.1
# Retain FFmpeg's normal H.264 fast paths. Thumb-2 and Clang's size
# optimization keep the single-CPU binary small without disabling them.
./configure --disable-all --disable-autodetect --disable-network --disable-debug --disable-doc \
    --disable-shared --enable-static --disable-gpl --disable-nonfree --disable-version3 \
    --enable-avcodec --enable-decoder=h264 --enable-parser=h264 \
    --enable-cross-compile --arch=arm --cpu=cortex-a9 --target-os=linux \
    --cc="$cc --sysroot=../sys" --ld=../arm-ld --host-cc=clang \
    --ar=llvm-ar --ranlib=llvm-ranlib --nm=llvm-nm --strip=llvm-strip \
    --extra-cflags="$flags" --disable-fast-unaligned --disable-small --enable-thumb --optflags=-Oz \
    --disable-runtime-cpudetect --disable-pthreads >../configure.log 2>&1 \
    || { tail -50 ../configure.log >&2; exit 1; }
grep -Fxq '#define FFMPEG_LICENSE "LGPL version 2.1 or later"' config.h
grep -Fxq '#define HAVE_FAST_UNALIGNED 0' config.h
grep -Fxq '#define HAVE_NEON 1' config.h
grep -Fxq '#define CONFIG_THUMB 1' config.h
avh_make -s libavcodec/libavcodec.a libavutil/libavutil.a >../ffmpeg.log 2>&1 \
    || { tail -50 ../ffmpeg.log >&2; exit 1; }

# Only the fbdev UAPI comes from the host, after all target include paths.
uapi=(-idirafter /usr/include)
if [[ ! -e /usr/include/asm ]]; then
    uapi+=(-idirafter "/usr/include/$(gcc -print-multiarch)")
fi
$cc $flags --sysroot=../sys -I. "${uapi[@]}" -std=c11 -O2 -Wall -Wextra -Werror \
    -c "$here/sink.c" -o ../sink.o
../arm-ld ../sink.o libavcodec/libavcodec.a libavutil/libavutil.a -o ../avh-video-sink
llvm-strip --strip-all ../avh-video-sink
# LLD can retain the first object's attributes. Check every input separately
# so one permissive runtime object cannot hide behind a strict executable.
llvm-readelf -A ../sink.o ../sys/lib/*.o ../sys/lib/{libc,libbuiltins}.a \
    libavcodec/libavcodec.a libavutil/libavutil.a ../avh-video-sink | awk '
    /^File: / { name = $0; files++ }
    /CPU_unaligned_access/ {
        tags++
        if (getline <= 0 || !/Not Permitted/) {
            print "Unexpected ARM alignment: " name > "/dev/stderr"
            bad = 1
        }
    }
    END { exit (bad || !files || tags != files) }
'
llvm-readelf -h ../avh-video-sink | grep -E 'Machine: +ARM$' >/dev/null
install -m755 ../avh-video-sink "$out/avh-video-sink"
echo "ARM H.264 sink built, relink inputs in $(cd .. && pwd)"
