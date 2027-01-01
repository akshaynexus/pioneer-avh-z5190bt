# VExpress H.264 video sink

`avh-video-sink` is an ARMv7 hard-float, Cortex-A9 NEON program with a static musl runtime. Feed a continuous **Annex B** H.264 elementary stream including SPS and PPS on stdin. The caller owns transport, authorization and timing. The sink renders each decoded picture as soon as the parser and decoder deliver it. Closing stdin drains the final access unit and any reordered pictures.

* `avh-video-sink --check < stream.h264` does no framebuffer I/O. On success, stderr gives the last picture's visible width and height, total picture count and cumulative eight-digit Adler-32. The checksum starts at 1 and covers the visible Y, U and V planes in display order, omitting stride padding. Stdout stays empty.
* `avh-video-sink /dev/fb0 < stream.h264` also writes the VExpress panel. It requires the `arm,vexpress,v2p-ca9` device-tree identity, the `Virtual FB` sysfs name and the matching fbdev driver ID. It requests 840×480×16 if Linux chose a fallback mode, checks the actual pitch and channel layout, and maps the virtual framebuffer. The last picture remains visible after EOF. No other device path is accepted.

Use 8-bit planar 4:2:0 with square pixels. The renderer supports limited and full range, BT.709 when signalled, and BT.601 otherwise. It centers an aspect-preserving nearest-neighbor fit. 800×480 lands at x = 20 through 819 with 20 black pixels on each side. Ignore touches in the bars and subtract 20 from panel x. For other sizes, compute the largest fitting rectangle by flooring the scaled dimension, center with integer division, then floor each source coordinate after scaling. A new SPS can resize the picture.

The decoder uses one CPU and retains the original display order without a frame-thread queue. FFmpeg uses Thumb-2 and its normal H.264 fast paths. The sink computes the visible-sample checksum in 16-byte NEON groups, then processes any tail one byte at a time. For unscaled images with even dimensions, the renderer reuses each chroma calculation across a 2×2 block. Scaled or odd-sized images use the same coefficients with the nearest-neighbor lookup. Both paths saturate directly to the target 5/6/5 bits.

Limits are 8 MiB per access unit, 2,359,296 coded pixels and 2048 visible pixels along either axis. Empty streams, reported decode errors and unsupported pixel formats fail with nonzero status. This is software decoding in an emulator. No real-time throughput or physical display support has been established.

## Build and test

Run from the repository root with Bash, GNU Make, tar with xz and gzip, sha256sum, Clang, LLD, LLVM binutils and Linux fbdev UAPI headers. Debian multiarch layouts also use `gcc -print-multiarch` to locate asm headers. Downloading missing archives needs curl. The tests use qemu-arm, host ffmpeg with libx264, ffprobe and Rust.

```sh
video=drivers/lts/projection/video
tmp=$(mktemp -d)
export AVH_CACHE="$tmp/cache"
"$video/build.sh" "$tmp/bin" "$tmp/work"
AVH_STRICT_OFFLINE=1 "$video/build.sh" "$tmp/bin-offline" "$tmp/work"
cmp "$tmp/bin/avh-video-sink" "$tmp/bin-offline/avh-video-sink"
"$video/test.sh" "$tmp/bin/avh-video-sink"
```

The cache defaults to `WORK_DIR/cache`. Each build verifies all three source digests before use and prints the path of a fresh work tree under `WORK_DIR`. Keep that tree for relinking. With `AVH_STRICT_OFFLINE=1`, any missing or invalid archive stops the build. The host tests generate Constrained Baseline and High fixtures, compare decoded samples with host FFmpeg, split start codes over pipe writes, switch resolution and exercise error paths. Only fixture generation invokes libx264.

The standalone ARM pixel test compares the vector checksum with a scalar reference for every row width from 1 through 2048, including unaligned starts. For every even width up to 840 it also checks both RGB565 channel orders, all four color matrices and guard pixels at both row edges. This test runs under `qemu-arm` and adds no guest files.

### Opt-in sustained AVC comparison

With both VExpress kernels built, run the following from the repository root.
The test also needs the pinned 8.11 `firmware/CVJ2791-G.avh`, Python 3,
cpio, unsquashfs, QEMU system ARM and the host video tools above.

```sh
AVH_RUNS=4 drivers/lts/projection/video/sustained.sh out/vm out/lts
```

The default sink comes from `out/lts/lab.cpio.gz`. Pass a third argument to
measure a specific static ARM executable. Both kernels boot the same temporary
initramfs. The test adds nothing to either installed image. The shared benchmark
worker pool schedules one guest per kernel per pair, using two virtual CPUs
apiece by default. `JOBS` sets the host thread budget and `AVH_BENCH_WORKERS`
caps concurrent guests. `AVH_BENCH_CPUS=1` brings up a single guest CPU for
a separate control run. Each guest runs both paths, alternating their order
between pairs. Even run counts balance which path runs first.

The two-second 840×480 fixture has 120 distinct High profile pictures at
60/1, with two I pictures and 118 P pictures. One fixed encoder thread makes
the input repeatable with a given x264 build. The host checks the packet
boundaries, decodes the clip independently and computes the cumulative visible
YUV checksum. The ARM sink must match the dimensions, picture count and
checksum on both paths. The direct path reads the Annex B file. The other
feeds the same access units through the stock 8.11 GStreamer 0.10
`appsrc ! queue ! h264parse ! capsfilter ! appsink` pipeline. The guest checks
the negotiated parsed caps, all 120 presentation timestamps and end of stream
before accepting the run.

The script prints a fresh results directory under `out/` or
`$AVH_VIDEO_RESULTS`. It contains input hashes, fixture metadata, per-guest
logs, `runs.csv` and `summary.json`. The guest monotonic clock measures from
just before launching the decoder through process exit, including checksum
work and any stock parsing. A deadline hit means the **whole clip** finished
in at most 2,000,000 µs. Missing it is recorded as a result. The reported
throughput divides 120 by elapsed seconds. No pacing, framebuffer rendering,
physical VPU or touch handling is involved. This test cannot establish
individual frame latency or playback speed on the board. Host contention and
the emulator affect elapsed times. Compare matched pairs with the same worker
budget. CPU time and peak RSS from guest `wait4` are reported separately for
the sink and parser, whose memory peaks can occur at different times.

### Compare two ARM sinks with rendering enabled

Set `AVH_VIDEO_BASELINE` to a previous static ARM executable to compare it
with the current one on the same Linux 6 kernel. For example, with a saved
baseline and a newly built candidate, run

```sh
AVH_VIDEO_BASELINE="$tmp/previous/avh-video-sink" AVH_BENCH_CPUS=1 AVH_RUNS=4 \
    drivers/lts/projection/video/sustained.sh out/lts out/lts "$tmp/bin/avh-video-sink"
```

In this mode only the second kernel directory is used. Its `lab.cpio.gz` must
contain the matching `lib/vfb.ko`. Omitting the third argument selects the sink
from that archive. Each pair boots four fresh 156 MiB VExpress guests, one for
each executable and input path. All four receive the same clip and initramfs.
Every guest starts with a blank virtual framebuffer and an empty GStreamer
registry. The timer includes conversion and rendering to the virtual panel.
After the decoder exits, the guest compares all 806,400 final RGB565 bytes
against a host conversion of frame 120. It also requires the first-frame
notification and the same visible YUV checks as the kernel comparison.

The summary identifies the two executables as `baseline` and `candidate`,
and records the paired time difference in microseconds. A negative difference
means the candidate completed sooner. Compare multiple pairs under similar
host load. QEMU shares the host CPUs with other builds and guests.

### Guest panel check

On the host, place these three generated files and the ARM tool in a disposable lab initramfs. The host reference uses the installed decoder and a separate Rust conversion so the check does not depend on a particular x264 version.

```sh
"$video/fixture.sh" "$tmp/main.h264" high
rustc --edition=2021 -O "$video/reference.rs" -o "$tmp/reference"
"$tmp/reference" "$tmp/main.h264" "$tmp/main.rgb565" >"$tmp/main.summary"
```

In the VExpress guest with devtmpfs and sysfs mounted, run the following with the tool in `/bin`, test data in `/` and the matching vfb module in `/lib`. Repeat with `baseline` to check both profiles. Load the module once.

```sh
busybox insmod /lib/vfb.ko vfb_enable=1 mode_option=840x480-16 videomemorysize=2097152
/bin/avh-video-sink /dev/fb0 </main.h264 2>/tmp/actual
busybox cmp /main.summary /tmp/actual
busybox dd if=/dev/fb0 bs=1680 count=480 2>/dev/null | busybox cmp - /main.rgb565
```

## Sources and redistribution

The glue and scripts in this directory use LGPL-2.1-or-later. `build.sh` records the exact download URLs, SHA-256 pins, configuration and compile commands. It builds unmodified upstream sources.

* [FFmpeg 9.1 source](https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz) supplies libavcodec and libavutil. Only the H.264 decoder and parser are enabled. The build disables GPL, version 3 and nonfree components and checks the resulting LGPL 2.1 or later designation. See `ffmpeg-9.1/LICENSE.md`, `COPYING.LGPLv2.1` and [FFmpeg licensing](https://ffmpeg.org/legal.html).
* [musl 1.2.6 source](https://musl.libc.org/releases/musl-1.2.6.tar.gz) supplies the C runtime. Retain `musl-1.2.6/COPYRIGHT` with the MIT terms and individual notices.
* [LLVM compiler-rt 21.1.8 source](https://github.com/llvm/llvm-project/releases/download/llvmorg-21.1.8/compiler-rt-21.1.8.src.tar.xz) supplies selected ARM arithmetic helpers under Apache-2.0 with LLVM exceptions. Retain `compiler-rt-21.1.8.src/LICENSE.TXT`. The two local alignment helpers follow [Arm RTABI32 §5.3.2](https://github.com/ARM-software/abi-aa/blob/main/rtabi32/rtabi32.rst).

For distribution of this static executable, supply the exact corresponding sources, this directory, all applicable notices and license texts, build instructions and relinkable inputs. Preserve the ability to modify and relink the libraries. Keep `sink.o`, `arm-ld`, `sys/` and the FFmpeg tree with the generated configuration and libraries. From that work tree, rebuild or replace the libraries and relink with the same target ABI.

```sh
cd ffmpeg-9.1
../arm-ld ../sink.o libavcodec/libavcodec.a libavutil/libavutil.a -o ../avh-video-sink
llvm-strip --strip-all ../avh-video-sink
```
