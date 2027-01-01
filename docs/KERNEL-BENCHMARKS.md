# Testing the controller and both Linux kernels

**Use Linux 3.14.19 as the reference and Linux 6.18.71 for the new driver and phone work.** The two ARM guests run in QEMU. A fast kernel boot, a fast first screen and smooth interaction measure different parts of the system. Neither kernel image is a USB update.

## What runs where

The display, controls and Material renderer run on the ARM controller. Both branches share that code. The earlier 3.14 and LTS pull request candidates both contained the same factory Linux 820 payload. Comparing those AVH files as if one booted 6.18 would measure the wrong thing.

Use the [controller VM](CONTROLLER-VM.md) for UI behavior, the paired Linux guests for timing and the [driver lab](../drivers/lts/README.md) for device models. The accelerated desktop display uses a host rasterizer. The native VM executes the controller renderer, window system and presenter under emulation. Neither reports panel refresh on the physical unit.

## Reproduce in this checkout

See [host prerequisites](BUILD.md#host) and the [6.18 dependencies](../drivers/lts/README.md#build-on-x86-64-linux). Use a space-free, executable temporary directory. Run each command after the previous one finishes. The build uses parallel jobs internally. Headless QEMU tests capture the serial console with standard input disconnected so they can also run from an interactive terminal.

```sh
./build.sh linux-3
./build.sh linux-3-test
./build.sh vm-test
./build.sh vm-native-test
./build.sh vm-linux-3-test
./build.sh vm-wireless-test
```

For interactive checks run `./build.sh vm` or `./build.sh vm-native`. Exit the window before another build. Try [the Material controls](MATERIAL-PARITY.md) with the available source and device reports. The default VM has no phone, real tuner signal or steering harness. A locked control can be the correct result. The native tests inject known reports and compare receiver requests against stock code.

```sh
./build.sh linux-6
./build.sh linux-6-test
./build.sh vm-linux-6-test
AVH_RUNS=3 ./build.sh vm-linux-compare
./build.sh vm-wireless-compare
drivers/lts/pcm/check-userspace.sh
AVH_RUNS=24 ./build.sh linux-compare
```

### Measuring the Material display

```sh
./build.sh vm-linux-compare
./build.sh vm-gerda-6-bench
AVH_PANEL_MOVES=720 ./build.sh vm-linux-compare
```

The first command alternates Linux 3.14.19 and 6.18.71 on VExpress.
Both guests have two Cortex-A9 CPUs and 256 MiB of RAM. The second
command boots only CPU 1 with 156 MiB of guest RAM and the read-only
Gerda NOR layout. It needs the verified Linux 6 driver lab. CPU 0 stays
parked. All runs use the same installed ARM Material service. No command
writes a device or prepares an update.

**Touch and framebuffer.** The Linux observer sends contacts through
uinput. It checks the press highlight before release on 24 alternating
EQ and Subwoofer taps. An inotify event wakes it on the first framebuffer
write. A paint counter from the same service loop confirms the last write.
The observer checks the complete page outside each timed tap. Both the
pressed state and the released page must be visible at the expected time.

**Continuous throughput.** The observer learns 13 distinct RGB565 scanlines
at the slider handle and checks the correct line after every completed
move. It sends the next move immediately. Each VExpress sweep contains
72 moves and each Gerda sweep contains 720. `AVH_PANEL_MOVES` selects
either length. FPS includes input injection, rendering, framebuffer writes,
acknowledgement and scanline readback. The observer measures the Material
process CPU clock separately and records its resident memory. The slowest
60-move window sums the successive measured latencies.

**60 Hz replay.** A second sweep issues 240 positions against four seconds
of absolute deadlines. The timed framebuffer guest requests high-resolution
timers and records the actual monotonic clock resolution. Each response
must match its reference scanline. A late start consumes the current
frame's budget. The observer keeps the original schedule after a miss,
checks every position and never discards a slow sample. On-time FPS is
the number of positions completed within their own slots divided by four.
The virtual panel records the input dispatch, the end of drawing and
the return from the last framebuffer write. The observer checks those
timestamps against its own input and readback on the same monotonic clock.
The report counts late writes and late verifications separately, even on
frames where only the status reply or readback exceeded the budget.
The normal panel runs with this instrumentation disabled. The test cannot
measure physical LCD scanout or touch scanning.

**Viewer.** The original ARM media stack and the host viewer exchange
62 taps and 72 EQ moves. Each move must reproduce the warmup pixels at
its position. All 13 reference images must differ. The combined SHA-256
and the 14 captured screen hashes must match across guests. Cancellation
restores the original image and profile. Viewer throughput includes pixel
checks and SDL dummy presentation. Latency to a decoded frame ends before
SDL presentation. Total tap time includes any settings save. Viewer boots
retain the periodic clock configuration used in earlier comparisons.

Each comparison produces `performance.html`, `metrics.json`, `times.csv`,
`evdev.csv`, `paced.csv`, `paint.csv`, `tap-writes.csv`, `touches.csv`,
`moves.csv`, hashes and logs. The paint trace uses nanoseconds from the
start of the four-second schedule. Tap writes use nanoseconds from
injection to the end of each press or release paint.
The report uses Python 3.9 or newer with the standard library. Percentiles
within each trial use nearest rank. The report takes the median across
trials and pools deadline counts. Compare the same number of workers at
similar host load. Absolute timings under parallel emulation depend on
CPU, memory and I/O contention.

### Run both comparisons at once

```sh
./build.sh all-compare
```

The default run schedules 63 trials. There are 24 kernel pairs, three
panel pairs per startup setup and three single-CPU Gerda panel runs.
The matched setup uses factory init and emulated SD on both kernels.
The live setup uses the interactive configuration. The four queues draw
from one pool with a slot for every two available host threads. A
32-thread machine can run 16 guests at once. Each finished trial frees a
slot for the next available job. AK Code receives a combined count of
completed trials. The combined report and logs are in `out/all-compare.*/`.

Set `AVH_RUNS` or `AVH_PANEL_RUNS` to change the number of pairs.
`JOBS` sets the host thread budget. `AVH_BENCH_WORKERS` caps the number
of concurrent trials, including across the combined run. Optional
`AVH_KERNEL_CPUS` and `AVH_PANEL_CPUS` restrict CPU affinity. Each guest
has a private disk or initramfs, log, output and frame hashes. The parent
checks audio, screen and touch results before reporting success.

When Linux exposes CPU topology and `taskset` is available, each worker
gets a disjoint set of host threads. The default 16-guest schedule on a
16-core, 32-thread host keeps SMT siblings with one guest. The shared
queue returns the same CPU allocation after each trial. The permitted
sets are recorded in `inputs.txt` and each assignment in `affinity.txt`.
Use `AVH_BENCH_PIN=0` to compare against free scheduling. In the combined
run, explicit kernel or panel CPU masks take precedence over automatic
placement.

A paired kernel run also produces `metrics.json` and `performance.html`.
To view separate single- and two-CPU runs together, pass their output
directories to `python3 tools/benchmark-report.py out/cpu-study --kernels
OUT_ONE OUT_TWO`. The report checks the CPU counts, kernel identities,
PCM signatures and latency ordering for every pair.

`vm-wireless-compare` uses the same worker limits. It stages one read-only
filesystem for the Linux 3 and Linux 6 transport checks and the separate
Linux 6 projection session. Each runs on an isolated virtual network.
The three serial logs are `out/vm/boot.log`, `out/vm/boot-lts.log` and
`out/vm/projection-lts.log`. Gerda runs use the `-gerda.log` suffix.

Concurrent measurements include host contention. Compare engines at the
same concurrency. For a latency study on an isolated host, set
`AVH_BENCH_WORKERS=1` and choose a CPU mask. The measurements below used
their stated CPU masks and scheduling and predate the worker pool.

### Per-CPU free pages on Linux 6

In 24 alternating pairs of Linux 6.18.71 builds, setting the initial
[per-CPU page list limit](../drivers/lts/percpu-pages.patch) raised median
startup `MemFree` from 234,916 to 242,448 KiB. Every pair showed more
free pages in the shared allocator. Both guests used two virtual CPUs
and 256 MiB, with up to 16 guests on 32 host threads. The pages on
CPU-local lists were already reusable. The 7.36 MiB difference reflects
where the allocator keeps free pages. Application memory was not measured.

Both builds produced matching PCM fingerprints. Each had two blocks
over 5 ms out of 24,000. The slowest DSP block took 119.5 ms with the
smaller lists and 7.5 ms with the default. Host scheduling affects
wall-clock measurements in QEMU. The parallel test cannot establish
real-time playback reliability on the receiver.

The comparison prints a unique `out/kernel-compare.*/` path. Keep `inputs.txt`, `times.csv`, `reference.txt` and the boot logs together. To reproduce the test host CPU affinity, prefix the last invocation with `taskset -c 4,5 env` on a host with those CPUs available. Run the native package and timing tests separately.

```sh
./build.sh receiver-native
(cd Builds/native-latest && sha256sum --quiet --check SHA256SUMS)
cargo run --offline --locked --release -p pioneer -- native-original
./build.sh vm-bench
./build.sh vm-render-bench
./build.sh vm-native-bench
```

For an A/B comparison, preserve the older `Builds/receiver-latest/application/material-home.o` in a separate directory before building this revision. Run `tools/compare-ui.sh /path/to/older/material-home.o Builds/receiver-latest/application/material-home.o`. Both objects must use the Material 07 controller API. The script only exercises the renderer and animation API, so the receiver telemetry can differ between revisions.

For full controller timing, pass two to eight directories containing sealed packages to `tools/compare-controller.sh`. For example, run `AVH_RUNS=3 tools/compare-controller.sh /path/to/previous-native Builds/native-latest`. The runner is compiled once. Independent replays can use one worker per available host thread, rotating the package launch order in each round. Events within a replay stay ordered. The script checks the package digests, verifies the unchanged Linux payload, identifies the runner and uses the same 60 Hz touch sequence on each controller. Look in `out/controller-compare.*/` for the recorded inputs and logs. Every time includes display presentation and late input handling. No Linux kernel boots in this test.

## Results, 1 January 2027

From one `./build.sh all-compare` run on a Threadripper 2950X with QEMU 11.2.0
and Clang 23.1.7. The kernel pairs ran on host CPUs 4 and 5 and the panel
pairs on CPUs 8 and 9, which have separate last-level caches. All guests had
two virtual Cortex-A9 cores and 256 MiB. Linux 6.18 handles touch faster.
Linux 3.14 moves data between processes about twice as fast, decodes audio
faster and, with matched storage and startup, shows its first screen sooner.
These are emulator timings, not head unit timings. The older tables further
down came from earlier builds and do not compare directly.

### Kernel and audio

Median of 24 cold starts each

| Median | 3.14.19 | 6.18.71 | Result | Pairs |
| --- | ---: | ---: | --- | --- |
| Start to ready | 1,831 ms | 1,334 ms | 6.18 27% lower, better | 6.18 ahead in 24/24 pairs |
| Free memory (more is better) | 234.4 MiB | 229.7 MiB | 6.18 2% lower, worse | 3.14 ahead in 24/24 pairs |
| Process round trip, p50 | 150 µs | 304 µs | 6.18 103% higher, worse | 3.14 ahead in 24/24 pairs |
| Process round trip, p99 | 274 µs | 482 µs | 6.18 76% higher, worse | 3.14 ahead in 24/24 pairs |
| Audio DSP per 5 ms block, p50 | 522 µs | 561 µs | 6.18 7% higher, worse | 3.14 ahead in 23/24 pairs |
| Audio DSP per 5 ms block, p99 | 632 µs | 734 µs | 6.18 16% higher, worse | 3.14 ahead in 19/24 pairs |
| ALAC decode to 24-bit | 965 ms | 1,053 ms | 6.18 9% higher, worse | 3.14 ahead in 24/24 pairs |
| AAC-LC decode to 24-bit | 916 ms | 989 ms | 6.18 8% higher, worse | 3.14 ahead in 24/24 pairs |
| ALAC decode to 16-bit | 1,108 ms | 1,212 ms | 6.18 9% higher, worse | 3.14 ahead in 24/24 pairs |
| AAC-LC decode to 16-bit | 1,038 ms | 1,112 ms | 6.18 7% higher, worse | 3.14 ahead in 24/24 pairs |

### Screen and touch, matched setup

Factory init and emulated SD card on both. Median of 3 runs.

| Median | 3.14.19 | 6.18.71 | Result | Pairs |
| --- | ---: | ---: | --- | --- |
| First screen after power-on | 5.78 s | 6.76 s | 6.18 17% higher, worse | 3.14 ahead in 3/3 pairs |
| First screen with saved profile | 5.82 s | 6.62 s | 6.18 14% higher, worse | 3.14 ahead in 3/3 pairs |
| Touch to new frame, p50 | 17.8 ms | 13.8 ms | 6.18 23% lower, better | 6.18 ahead in 3/3 pairs |
| Touch to new frame, p95 | 23.6 ms | 20.7 ms | 6.18 13% lower, better | 6.18 ahead in 2/3 pairs |
| Touch to new frame, slowest | 30.8 ms | 31.8 ms | 6.18 3% higher, worse | 3.14 ahead in 2/3 pairs |

### Screen and touch, live setup

Linux 6 uses its own init and a virtio disk here, so this is not kernel against kernel. Median of 3 runs.

| Median | 3.14.19 | 6.18.71 | Result | Pairs |
| --- | ---: | ---: | --- | --- |
| First screen after power-on | 5.89 s | 4.56 s | 6.18 22% lower, better | 6.18 ahead in 3/3 pairs |
| First screen with saved profile | 5.85 s | 4.73 s | 6.18 19% lower, better | 6.18 ahead in 3/3 pairs |
| Touch to new frame, p50 | 16.8 ms | 13.6 ms | 6.18 19% lower, better | 6.18 ahead in 3/3 pairs |
| Touch to new frame, p95 | 22.4 ms | 22.8 ms | 6.18 2% higher, worse | 3.14 ahead in 2/3 pairs |
| Touch to new frame, slowest | 28.7 ms | 29.1 ms | 6.18 2% higher, worse | 3.14 ahead in 2/3 pairs |

DSP blocks over 5 ms: 0 of 48,000.

## Controller measurements

The controller and Linux workbench run on different processors in the
emulator. Switching Linux kernels does not replace the controller's
display path. On the same host, the accelerated controller VM showed all
288 EQ moves at 60 fps. The full VM must also run the original display
code and perform framebuffer ownership checks.

With the Android Auto level fix, the ARM drawing test recorded 5,832
changed frames over six runs. All finished within 16.67 ms. Median drawing
time went from 1.38 to 0.53 ms for an EQ move and from 2.89 to 0.52 ms
for expanded EQ, using the PR 1 renderer as the baseline. Median time to
draw the first changed page went from 4.12 to 2.69 ms. These figures
exclude copying the result to the receiver display.

The full VM showed 8.60 distinct EQ frames per second during EQ drags, up from
7.69 for PR 1 and 7.70 for PR 2. All 15 page changes worked,
but four of 15 short presses lacked a visible highlight in a typical run.
Use the full VM to check the display path and handoffs. Measure physical
touch latency and refresh separately on a test unit before assuming 60 fps.

## Linux panel and touch

Start with `./build.sh vm` to exercise the Material 07 controller. To try the separate Linux workbench, run `./build.sh vm-linux-3`, close it, then run `./build.sh vm-linux-6` after building Linux 6. They use the same Material 05 userspace, virtual display and input devices, and original media libraries. This is an independent way to check the guest kernel. Only the controller VM runs the 07 receiver menus. All three commands leave the receiver untouched.

The [panel comparison](../tools/compare-panels.sh) checks guest identity and both virtual CPUs on every boot. Each run boots once for the original framebuffer and input checks, again for the live viewer, then a third time for a cold restart with the saved profile. The viewer checks theme and audio edits, drag behavior, a favorite, screen navigation and persistence. It times each of 62 touch down/up pairs until the new frame arrives, before SDL draws or saves it. First-frame timing includes guest startup and library initialization.

### Live storage and kernel isolation

The Linux 6 interactive guest loads the uncompressed kernel into emulated RAM, uses kernel random devices and starts BusyBox directly. The stock `rcS` script still launches the installed Material service. A small display initramfs loads just the devices needed by each boot. The default live guest reads the same immutable SquashFS via virtio block. This avoids emulating an SD controller FIFO word by word. PID 1 checks the selected root, block write protection and SquashFS mount flags. The first, non-interactive boot still uses the Panasonic startup wrapper and MMC. The separate Gerda CPU1 test uses the NOR partition throughout.

To isolate the simulated disk from the kernel and init differences, run these after building both guests. Choose the same pinned cores for every comparison and avoid other heavy jobs during the run.

```sh
AVH_RUNS=4 ./build.sh vm-linux-compare
AVH_LTS_STORAGE=mmc AVH_RUNS=4 ./build.sh vm-linux-compare
AVH_LTS_INIT=stock AVH_RUNS=4 ./build.sh vm-linux-compare
./build.sh vm-gerda-6-test
```

The second command keeps the Linux 6 live init but uses emulated SD on both sides. The third also restores Panasonic's init wrapper on both. The packed-kernel comparison below always uses a shared initramfs. Its timing excludes the panel, virtio disk and factory startup scripts.

### Historical three-pair panel reference

| Median of three runs | 3.14.19 | 6.18.71 |
| --- | ---: | ---: |
| Earlier tap, p50 | 106.63 ms | 94.77 ms |
| Updated tap, p50 | 29.69 ms | 49.61 ms |
| Updated tap, p95 | 35.78 ms | 57.71 ms |
| Updated first frame | 9.63 s | 13.70 s |
| Updated first frame with saved profile | 9.85 s | 13.72 s |

The updated guest waits for input and control messages together, and converts a solid run of pixels to UYVY once. The two changes together reduced median tap time by **72% on 3.14** and **48% on 6.18**. The 14 frame fingerprints and touch coordinates matched across all 12 runs, including the earlier build. The Home fingerprint excludes the live clock. Each three-pair set used a single paired run followed by two alternating pairs, pinned to host CPUs 4 and 5. Both guests ran with two virtual cores, 256 MiB RAM, `nohz=off` and `highres=off`. Keep the output of `out/panel-compare.*/` to inspect the raw taps and frame hashes.

## Historical 24-pair Linux reference

The original comparison used QEMU 11.2.0 on a Threadripper 2950X with host CPUs 4 and 5, VExpress Cortex-A9, two virtual CPUs, 256 MiB and a shared compressed guest. Two sets of 12 alternating pairs gave 24 cold starts per kernel. Both sets used identical kernel files, device trees, test programs and guest archives. Boot time includes QEMU startup and stops at the guest program's first ready marker. The memory sample is MemFree at that point. Kernel configurations and device trees differ, so these figures compare the two builds as configured.

| Median of 24 runs | 3.14.19 | 6.18.71 |
| --- | ---: | ---: |
| Start to ready | 1,861 ms | 2,297 ms |
| Free memory | 240,072 KiB | 229,920 KiB |
| 128-byte process round trip, p50 | 150.0 µs | 330.5 µs |
| Round trip, p99 | 264.0 µs | 513.5 µs |
| Stereo DSP per 5 ms block, p50 | 512.5 µs | 549.0 µs |
| Stereo DSP per 5 ms block, p99 | 618.5 µs | 711.0 µs |
| ALAC 24-bit input to S24_LE | 945.0 ms | 1,048.5 ms |
| AAC-LC to S24_LE | 895.2 ms | 975.6 ms |
| ALAC 24-bit input to S16_LE | 1,105.4 ms | 1,224.3 ms |
| AAC-LC to S16_LE | 1,026.2 ms | 1,114.6 ms |

The [workload](../tools/kernel-workload.c) measures 2,000 process round trips and 1,000 DSP blocks per boot after warmup. Each block contains 240 stereo frames at 48 kHz with music filtering and unequal left and right delays. Across both kernels **zero of 48,000 measured blocks** exceeded 5 ms. This times DSP computation only. The file tests include process startup and decoding around 4.1 seconds of audio. They always run 16-bit first. Compare each row across kernels, as caching and output format both affect the result.

The [runner](../tools/compare-kernels.sh) checks lengths, output fingerprints and guest completion. All 48 starts produced matching DSP and audio results. Linux 3 reached the ready marker first in 24 of 24 pairs and had the lower median DSP time in 22 pairs. The slowest individual DSP blocks were 3.431 ms on 3.14 and 1.522 ms on 6.18. Earlier trials before adding the 6.18 virtual console are separate from this comparison. These short runs cannot establish physical reliability.

### Sustained playback

Run `AVH_RUNS=2 AVH_STREAM_LOOPS=8 ./build.sh linux-compare` to add
a paced [PCM consumer](../tools/stream-sink.c). This separate test reads
24-bit stereo at 48 kHz from the ARM decoder and DSP through a bounded pipe.
Each track primes four 240-frame periods, then the consumer requests more
data every 5 ms. The clock includes scheduling and time blocked on reads.
Each kernel processed 6,299,648 frames across two ALAC and two AAC-LC runs,
about 131 seconds in total. Frame counts and output fingerprints matched.

| Playback timing | 3.14.19 | 6.18.71 |
| --- | ---: | ---: |
| Timed reads | 26,234 | 26,234 |
| At least 5 ms late | 2 | 5 |
| At least 20 ms late | 0 | 0 |
| Largest delay | 5.579 ms | 17.322 ms |

Both stayed inside the modeled 20 ms buffer. Several late reads can
come from a single scheduling stall. These are timing observations in QEMU,
not counts of audible glitches. This test uses no real sound card or radio.
The guest archive for this test is
`699188885ac565fed8ab3f524e1a6a9a608efd1f7c9ea051a740b5682be157bc`.
The default benchmark omits the consumer and keeps the guest below unchanged.

### Reproduction identifiers

| Artifact | SHA-256 |
| --- | --- |
| Shared guest | `2508d221d3c4228cc019641a2fabb2d50dadbe047c541b5fcd52ea104955e7dd` |
| 3.14.19 zImage | `319e05e34480236dfc37fa246e0e63430d77f12e504e7803916fe5440e8b5014` |
| 6.18.71 zImage | `7f58e76a56f81f3c022be89d360b5914bbadf2067292061794c4f40a74a56f0d` |

## What is still unverified

* VExpress boot logs contain unmodeled-device warnings, including legacy USB and AMBA probes on 3.14 and clock-provider device links on 6.18. The paired workloads use RAM, CPU, sockets and emulated storage. They do not depend on those peripherals. In the full Linux 6.18 panel guest the factory udev script also tries to access the removed `/proc/sys/kernel/hotplug` setting. The virtual input and screen checks still complete.
* The 6.18 inventory covers 163 stock entries. Fourteen are partial ports, including the SMSC board setup. Six retired interfaces have no direct 6.18 equivalent. The controller model, library, renamed and upstream entries still need hardware validation. Compare `out/lts/driver-coverage.tsv` against the actual Gerda board before making any hardware claim.
* The [LIVI work](LIVI-PORTS.md) includes buffered stereo, separate high-pass and delay controls, phone volume and navigation prompts. Both kernels can produce identical 24-bit PCM files through the receiver ALSA library. The 6.18 lab adds the virtual Gerda device path. No real speakers, video decoder hardware, wireless phone sessions or native Atmos stream were tested.
* The native package retains the pinned factory Linux payload. Hardware startup, safe recovery and physical timing remain separate from VM checks. Nothing in the comparison installs a file or sends data to the receiver.
