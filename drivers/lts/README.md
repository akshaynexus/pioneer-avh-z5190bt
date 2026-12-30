# AVH-Z5190BT Linux 6.18.71 ARM lab

This target boots Linux on a **QEMU VExpress Cortex-A9**. The physical
Gerda-C boot and peripheral initialization are incomplete. Keep the
generated files off USB. The target works on a copy of upstream Linux
and reads the pinned CVJ2791-G 8.11 image. It never modifies the AVH,
starts a receiver update or changes the existing 3.14 build targets.

## Build on x86-64 Linux

Use GNU make and coreutils, Bash, Git, curl, xz, gzip, cpio, bc, flex,
bison, Perl, pkg-config, libelf, OpenSSL and liblzo2 development files,
Clang/LLVM including LLD (tested with LLVM 23), Rust and the ARMv7 musl
target. The project tool bootstrap provides unsquashfs, Unicorn 2 and
qemu-system-arm. Use a space-free absolute TMPDIR with executable files
and several GiB free. Repository paths may contain spaces.

```sh
rustup target add armv7-unknown-linux-musleabihf
tools/get-tools.sh
tools/get-firmware.sh
JOBS=8 ./build.sh linux-lts
./build.sh linux-lts-test
```

The build verifies the [kernel and regulatory archives](SHA256SUMS),
checks out the pinned [AIC8800D80 source](radio.sh) and builds only its
USB transport. An offline repeat needs both archives under
`drivers/sources` or `AVH_CACHE` and `AIC_SOURCE` set to an absolute path
to a local Git checkout containing the pinned revision. Set
`AVH_STRICT_OFFLINE=1` after provisioning these inputs and the local tools.

A successful build switches `out/lts` to the new result. It contains
`zImage`, the VExpress DTB, `lab.cpio.gz`, kernel configuration,
`Module.symvers`, module list, boot log, board checks, size report,
driver inventory and SHA-256 manifest. These are private lab files.
The initramfs includes extracted vendor libraries. The test target
verifies the manifest before booting the existing guest without disks
or network access. It records a separate replay log. A new full build
also reruns the board comparisons. See the [two-kernel audio test](../../docs/LIVI-PORTS.md)
for the optional stereo codec experiment.

## What passed in emulation

| Area | Exercise | Still needed on Gerda |
| --- | --- | --- |
| [Board](board/README.md) | Compare original DTB, timer, two serial ports, GPIO and L2 behavior. Boot BusyBox against read-only NOR in QEMU. | Machine initialization, interrupt routing, cache and GPIO activation, DMA coherence and physical boot. |
| [ISC](isc/transport.c) | 2,064 reference vectors, 32-channel message transport, queue saturation, memory and notification tests. | Real reserved memory and five interrupt bindings for the [peer interface](isc/peer.c). Stock DT lacks the required mapping. |
| [PCM](pcm/README.md) | 22 ALSA endpoints. Match 920 preparation, 10 playback and four capture packets against ARM reference code. | Controller-side DMA, clocks, timing and real audio routing. |
| [Video](vpu/README.md) | Run the stock VPU library against the VM buffer interface. | Physical codec, clock, interrupts and display integration. |
| [I²C](i2c/README.md) | Match 1,254 register accesses across 21 transfers. | Clock, pins, interrupt routing and real devices. |
| [USB device](usb/README.md) | Panasonic controller model, iAP2 bulk and CDC-NCM traffic both ways, teardown and audio configuration. | Physical controller, PHY and DMA. The dummy controller cannot stream isochronous UAC2 audio. |
| [Android Open Accessory](aoa/aoa-acs.c) | Accessory and HID nodes, control requests, bulk packets and disconnect while reading against a guest gadget. | Physical USB host and phone session. The port uses dynamic device numbers. |
| [Radios](radio.sh) | Load Bluetooth, Broadcom and AIC8800D80 modules and bring up two simulated Wi-Fi radios. | Chip detection, board data, calibration, RF tests, phone pairing and projection. |

The 6.18.71 test kernel measured 3,342,864 bytes, leaving 179,184 bytes
in the 3,522,048-byte stock kernel field. That size check excludes the
initramfs and modules. It says nothing about bootloader compatibility.

`out/lts/driver-coverage.tsv` classifies 35 stock modules and 128 built-ins.
A matching name or upstream capability does not demonstrate equivalent
behavior. Twelve records are partial ports. The physical USB controller
has a model, the Gerda SMSC Ethernet platform setup is missing, and eight
older records have no direct match. Inspect [the mapping rules](inventory.sh)
before changing this list. The Material renderer runs on a separate
controller, so this port has no demonstrated frame-rate benefit.
