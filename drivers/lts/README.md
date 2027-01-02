# AVH-Z5190BT Linux 6.18.71 ARM lab

This target boots Linux on **QEMU VExpress Cortex-A9** and tests a Gerda-C
configuration with one CPU, 156 MiB and a read-only NOR root. The physical
Gerda-C boot and peripheral initialization are incomplete. Keep the
generated files off USB. The target works on a copy of upstream Linux
and reads the pinned CVJ2791-G 8.11 image. It never modifies the AVH,
starts a receiver update or changes the existing 3.14 build targets.

## Build on x86-64 Linux

Use GNU make and coreutils, Bash, Git, curl, xz, gzip, cpio, bc, flex,
bison, Perl, Python 3, readelf, qemu-arm, pkg-config, libelf, OpenSSL and liblzo2 development files,
Clang/LLVM including LLD (tested with LLVM 23), Rust, Cargo and the ARMv7 musl
target. The project tool bootstrap provides unsquashfs, Unicorn 2 and
qemu-system-arm. Use a space-free absolute TMPDIR with executable files
and several GiB free. Repository paths may contain spaces.

```sh
rustup target add armv7-unknown-linux-musleabihf
JOBS="$(nproc)" ./build.sh linux-6
./build.sh linux-6-test
./build.sh linux-6-gerda-test
./build.sh vm-wireless-6-test
./build.sh vm-wireless-gerda-6-test
```

On a clean x86-64 Linux host the build checks for the stock image and
project tools first. It fetches missing inputs through `tools/get-firmware.sh`
and `tools/get-tools.sh`, which verify their pinned hashes. A previous 3.14
build is optional. `linux-lts` and `linux-lts-test` remain aliases.

The build verifies the [kernel and regulatory archives](SHA256SUMS),
checks out the pinned [AIC8800D80 source](radio.sh) and builds only its
USB transport. The [projection build](projection/README.md) also needs a pinned LIVI checkout,
FFmpeg, musl, compiler-rt, the locked Rust dependencies, and host FFmpeg
with the libx264 encoder to generate the reference streams. An offline repeat needs both archives under
`drivers/sources` or `AVH_CACHE` and `AIC_SOURCE` set to an absolute path
to a local Git checkout containing the pinned revision. The decoder build
also needs the locked Rust dependencies for `avh-audio --features airplay`
in the local Cargo cache or the offline bundle. Set `AVH_STRICT_OFFLINE=1`
after provisioning these inputs and the local tools.

The default job count is the number of available processors. Projection,
media, radio, USB, I²C and accessory builds run in parallel. The media
build links PCM and video against the ISC symbols it just built. Each
module is stripped and checked independently before the sorted inventory
and guest archives are generated.

On the small Gerda memory map the [page allocator](percpu-pages.patch)
starts with `vm.percpu_pagelist_high_fraction=384`. This sets the high mark at about
1/384 of each zone across all per-CPU free lists, subject to the kernel's minimum
of four allocation batches. On the 256 MiB guest the high mark is about
82 pages per CPU, close to the 90 on 3.14. The rest stay available to the
shared allocator. These pages were already reusable, so an increase in
`MemFree` does not imply the same reduction in working memory. The batch
size and CMA reservation are unchanged. Writing zero to the sysctl restores
Linux 6.18's automatic sizing.

The AIC8800D80 test boots a separate guest without any preloaded wireless
drivers. The same BusyBox watcher and simulated storage, loader, radio,
disconnect and replug sequence run on 3.14 and 6.18. The latter must load
cfg80211 between the firmware loader and the network driver. Both builds run
the same ARM usbfs and receiver startup fixtures. The adapter IDs and USB
transactions are simulated. Module insertion and sysfs checks run in each
kernel. The cold-start log is saved as `aic.log`.

A successful build switches `out/lts` to the new result. It contains
`zImage`, the VExpress DTB, `lab.cpio.gz`, kernel configuration,
`Module.symvers`, module list, boot log, board checks, size report,
driver inventory and SHA-256 manifest. These are private lab files.
The initramfs includes extracted vendor libraries. The test target
verifies the manifest before booting the existing guest without disks
or network access. It records a separate replay log. A new full build
also reruns the board comparisons. Rebuild once if the existing image
predates the audio bridge test.

Run `./build.sh vm-linux-3` first. With a current LTS build, `./build.sh vm-linux-6` runs the same Material workbench on 6.18. `./build.sh vm-linux-compare` compares framebuffer touch, profile restore and display timing on both. The default live panel needs `virtio_blk` as well as `virtio_console`, `virtio`, `virtio_ring` and `virtio_mmio`. Rebuild an older lab before using these targets. Set `AVH_LTS_STORAGE=mmc` to time the original virtual SD path. `AVH_LTS_INIT=stock` selects both the original init and SD path on VExpress. Gerda always uses NOR. See [Linux panel and touch](../../docs/KERNEL-BENCHMARKS.md#linux-panel-and-touch).

The [audio check](audio.sh) stages a stripped ARMv7 musl decoder and one
30-byte synthetic input in the initramfs. With flat preset B and the
usual 0.19 gain, the three left/right pairs must decode to `(1, −1)`,
`(14167, −65524)` and `(1593835, −1593836)`. BusyBox compares all 24
output bytes. The kernel image itself contains no decoder.

After `AVH-AUDIO24-PASS`, the [music test](pcm/README.md#decoded-stereo-playback)
uses those bytes for virtual USB/local playback through the stock ALSA
library, the music DSP and the Gerda PCM driver. It checks bypass and
independent left/right delays before printing `AVH-AUDIO-BRIDGE-PASS`.
Both markers are required on initial boot and replay. With both VM
kernels built, run `drivers/lts/pcm/check-userspace.sh` to compare the
same decoder and DSP through ALSA's file plugin on 3.14 and 6.18.

## What passed in emulation

| Area | Exercise | Still needed on Gerda |
| --- | --- | --- |
| [Board](board/README.md) | Compare original DTB, timer, two serial ports, GPIO and L2 behavior. Boot BusyBox against read-only NOR in QEMU. | Machine initialization, interrupt routing, cache and GPIO activation, DMA coherence and physical boot. |
| [ISC](isc/README.md) | 2,064 stock vectors, real `libisc.so` and `funcmng` calls, 32 channels, saturation, slot wakeups and mapping rollback. Run 11 stock `libcom.so` worker lifecycles with 44 exchanges and error recovery. | Verify the reserved memory and delivery of all five [peer interrupts](isc/peer.c). |
| [PCM](pcm/README.md) | 22 ALSA endpoints. Match 920 preparation, 22 playback and 13 capture packets against ARM reference code. Test short drains, delayed microphone startup and xrun recovery through the original ALSA library. | Controller-side DMA, clocks, timing and real audio routing. |
| [Buffered stereo](audio.sh) | Decode ALAC24 to S24_LE at 48 kHz, read back DAP2 settings and compare the virtual peer's audio and padding in two DSP modes. | Live client integration and physical output. |
| [Video](vpu/README.md) | Exercise stock VPU, Bellagio OpenMAX and ScreenStream code. Check the original GStreamer parser at 30 and 60 fps. Submit 120 pictures before and after module reload and decode the captured stream in software. | Physical codec, clock, interrupts and display integration. |
| [I²C](i2c/README.md) | Bus 3, 89 private controls, 2,053 register accesses across clock setup and 44 transfers, 204 interrupts, timeout recovery, suspend, resume and rebind. | Confirm the clock, pins, interrupt routing and real devices before enabling the board node. |
| [USB device](usb/README.md) | Panasonic controller model, PIO register sequencing, iAP2 bulk and CDC-NCM traffic both ways, teardown and audio configuration. | Physical controller, PHY and DMA. The separate Panasonic fixture checks UAC2 packets and timing in RAM. |
| [USB host](GAPS.md#usb-host-usbehci-panasonicc-usbhub-gerdah) | Match the stock power, pin and setup register sequences. Switch port power through funcmng's files on a virtual root hub and reload the module. | Physical ports, PHY, interrupts, DMA through the system cache and over-current. |
| [Root filesystem](rootfs/README.md) | Boot a staged 8.11 root from emulated NOR. Load every driver, mount ext4 `/data` with the stock script and keep a file across a remount. | The stock services on the board, and writes to real flash. |
| [Android Open Accessory](aoa/aoa-acs.c) | Exercise bulk stalls, asynchronous reports, suspend, reset, disconnect and HID re-registration against a guest gadget. | Physical USB host and phone session. The port uses dynamic device numbers. |
| [Phone projection](projection/README.md) | Linux 6 runs the LIVI-based Android Auto and CarPlay processes. Virtual Android Auto over USB and wireless, separate CarPlay discovery and loopback media. | Real pairing, trust, the wired authentication chip, complete iPhone session and physical microphone. |
| [Radios](radio.sh) | Load Bluetooth, Broadcom and AIC8800D80 modules and bring up two simulated Wi-Fi radios. | Chip detection, board data, calibration, RF tests, phone pairing and projection. |

The 6.18.71 test kernel measured 3,501,024 bytes, leaving 21,024 bytes
in the 3,522,048-byte stock kernel field. That size check excludes the
initramfs and modules. It says nothing about bootloader compatibility.

`out/lts/driver-coverage.tsv` classifies 35 stock modules and 128 built-ins.
A matching name or upstream capability does not demonstrate equivalent
behavior. Fifteen records are partial ports, including the Panasonic
controller with an opt-in PIO backend. Six older APIs are retired and one
entry is a library. See [the port notes](GAPS.md) for the remaining work.
The rest map to 78 modules, 48 built-ins, 14 upstream features and one
renamed component. Inspect [the mapping rules](inventory.sh) before changing
this list. The Material controller has a separate renderer. Its physical
refresh rate cannot be inferred from the [Linux measurements](../../docs/KERNEL-BENCHMARKS.md).

Each clean build verifies the partial ports against both guest logs and the
board tests before publishing `out/lts/ports.html` and `out/lts/ports.json`.
The JSON lists the exact markers and log files for each entry. Missing tests,
including a missing second Ethernet or VPU stream run, stop the build.
Run `python3 drivers/lts/port-report.py out/lts --output out/port-checks`
to recheck an existing lab without altering its checksum manifest. Earlier
builds that lack the new markers need a fresh `./build.sh linux-6`.
The [remaining work checklist](../../todo.md) tracks open software and
receiver checks for each stock entry.
