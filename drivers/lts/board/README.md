# Gerda-C board support for Linux 6.18.71

These built-in ARM drivers target the AVH-Z5190BT 8.11 device tree. They are
a development port. The QEMU test runs on VExpress and does **not** establish
that Linux can start on the physical receiver. Keep the flash contents intact.

## CPU1 and the full ARM guest

After `./build.sh linux-6`, use `./build.sh linux-6-gerda-test` for the
full driver suite, `./build.sh vm-gerda-6-test` for the Material workbench
and `./build.sh vm-wireless-gerda-6-test` for both radio paths and the
[local projection service](../projection/README.md). The first two virtual
cores exist at reset. CPU 0 parks and Linux runs on MPIDR 1 with 156 MiB.
The emulated NOR is a disposable copy and its root is read-only. The
VExpress LAN9118 runs in 16-bit mode. The matching [machine checks](check-guest.sh)
reject an unexpected CPU, RAM range or root partition in the driver and
wireless guests. The Material observer checks its own mount and CPU identity.

The separate board DTB also records the [MN controller](../i2c/README.md)
as disabled. Its interrupt is SPI 112. A physical clock provider is still needed.

## Reproduce the checks

Use a fresh, disposable 6.18.71 tree in a path without spaces. The parent
kernel build invokes `integrate.sh`. For a tree already configured with the
parent's ARM configuration, the standalone steps from the repository root are

```sh
drivers/lts/board/integrate.sh "$kernel"
make -C "$kernel" ARCH=arm LLVM=1 -j"$(nproc)" zImage arm/avh-vexpress-v2p-ca9.dtb modules headers
drivers/lts/board/check.sh "$kernel" firmware/CVJ2791-G.avh "$report_dir"
```

`CONFIG_AVH_GERDA_DMA_ALIGN=y` selects 128-byte ARM DMA minimum alignment and
builds the outer-cache code. This changes the kernel layout, so rebuild
external modules against that same configuration. The option is off by
default outside the parent build. Physical GPIO and cache registration stay
disabled. The dedicated QEMU fixture registers a GPIO chip backed by SRAM.

The checker needs clang, LLD, llvm-readelf, rustc, Unicorn 2, liblzo2,
unsquashfs, cpio, gzip, GNU dd, the kernel's dtc and qemu-system-arm with
VExpress, the generic loader and 16-bit LAN9118 support. It uses the
kernel's exported ARM headers and
`CONFIG_SMSC911X=m`. The checker stages `mdio-bus.ko` and `libphy.ko`
when `CONFIG_MDIO_BUS` and `CONFIG_PHYLIB` are modular. Built-in providers
also work. It writes the original `gerda.dts` and `gerda.dtb`, the derived
`gerda-linux6.dts` and `gerda-linux6.dtb`, and the logs `registers.log`,
`machine.log`, `reject.log`, `override.log` and `rom.log` to the report directory.
No proprietary image or disassembly is committed here.

* `AVH-GERDA-DTB-PASS` pins the 8.11 package, extracts the 2,520-byte FDT
  at offset `0x225ea00` and recompiles the decompiled DTS. The result must
  match every byte of the original FDT, including legacy phandles and both
  memory nodes. The following 40 bytes of package padding lie outside the FDT.
* `AVH-GERDA-PLACEMENT-PASS` executes the linked Linux 6 ARM decompressor's
  `fdt_check_mem_start()` in Unicorn using both trees at three candidate
  load locations. It checks the memory reservation map and boot CPU fields.
* `AVH-GERDA-MACHINE-PASS` checks the registered machine name and compatible
  string, the GIC, fixed-clock and timer match tables, and both UARTs and
  NOR through their platform driver descriptors. [machine.rs](machine.rs)
  runs the old and new GIC translation callbacks for every interrupt tuple
  in the stock tree and rejects truncated tuples.
* `AVH-GERDA-ROOT-PASS` boots Linux with one CPU online using the Gerda
  machine descriptor on VExpress. Without an initramfs it mounts the
  read-only SquashFS directly from mtdblock1 and runs the original BusyBox
  shell as PID 1. It checks the CPU mapping, RAM limit, active ttyS0 console
  and delivery of TWD interrupts. The vendor `/init` is never started.
* `AVH-GERDA-TIMER-PASS`, `AVH-GERDA-UART-PASS`, `AVH-GERDA-SIOEXT-PASS`,
  `AVH-GERDA-GPIO-PASS` and optionally `AVH-GERDA-L2-PASS`
  run the actual linked ARM instructions in Unicorn. The harness loads the
  uncompressed 3.14.19 image from the pinned package and the new ARM Image.
  The harness selects ARM or Thumb-2 entry points from the 6.18 configuration.
  It compares MMIO offsets, access sizes, write values and selected return
  values using synthetic registers. It does not model order relative to other
  CPUs, physical timing, interrupt delivery, clock gating, pin muxes or RF.
* `AVH-GERDA-SMSC911X-PLATFORM-PASS` follows the stock init to its platform
  registration call and compares the name, ID, resource names and ranges,
  IRQ, flags, PHY and MAC defaults with the linked 6.18 descriptor. The
  VExpress translation rejects the physical range and malformed VM resources.
* `AVH-GERDA-SMSC911X-BRIDGE-PASS` runs the stock bridge operations and the
  ones linked into the private `smsc911x.o` on one register model. See
  [smsc-reference.rs](smsc-reference.rs).
* `AVH-GERDA-NOR-GEOMETRY-PASS` compares the size, sector size, minimum
  write unit and page size produced by the stock ARM probe and the new
  read-only geometry helper. It checks for ROM and no-erase flags on 6.18.
* `AVH-GERDA-REJECT-PASS` boots a separate fixture with a changed rootfs
  partition length and undersized Ethernet, GPIO and both serial windows.
  It checks that each driver refuses the malformed input. A second negative
  boot uses valid resource sizes with an empty flash aperture and the
  VExpress 32-bit Ethernet width. The five probe failures in `reject.log`
  and the NOR and SMSC refusals in `override.log` are expected.
* `AVH-GERDA-ROM-PASS` transplants the NOR node into a temporary VExpress
  fixture. A read-only pflash file holds the original SquashFS at its board
  offset. The guest checks all seven MTD names, offsets, sizes, sector
  geometry, end-of-device reads and write protection. It compares unaligned
  reads across a page and two sector boundaries to independent package data.
  It mounts mtdblock1, runs BusyBox and compares it to an independently
  extracted copy. The remaining partitions are synthetic.
* `AVH-GERDA-GPIO-CDEV-PASS` checks Linux GPIO v2 ownership of all 195
  lines. It exercises the 194 general lines in both directions. The board
  owns line 150 throughout. [GPIO checks](GPIO.md) also cover grouped I/O,
  concurrent access and the dedicated backup interrupt.
* `AVH-GERDA-UART-TTY-PASS` and `AVH-GERDA-SIOEXT-TTY-PASS` use the stock
  glibc and the actual serial-core interfaces at `ttyS0` (4,64) and `ttySM0`
  (4,128). Both ports run concurrently. Each opens three times and transfers
  a 257-byte binary pattern at 9,600, 115,200 and 921,600 baud on each open.
  The guest compares all 2,313 bytes per port and the RX/TX counters.
  On each open, ttySM0 also tests flushing a paused queue, sending XOFF
  and XON under CTS backpressure, then draining 95 bytes in order on
  release. This transfers another 291 bytes on ttySM0 across three opens.
* `AVH-GERDA-MDIO-PASS` reads the internal PHY at address 1 through
  `SIOCGMIIPHY` and `SIOCGMIIREG`, compares its ID with sysfs and checks
  the driver's name and platform bus identifier through `SIOCETHTOOL`.
  The pinned Linux 3.14.19 sources in
  `drivers/net/ethernet/smsc/smsc911x.c` and `drivers/net/phy/phy.c`
  provide the internal address mask and the ioctl read behavior.
* `AVH-GERDA-SMSC911X-PASS` loads the upstream modules in dependency
  order, verifies the interface belongs to `smsc911x.0` and uses stock
  BusyBox arping during the serial tests. A private Unix socket pair
  connects QEMU to [ethernet.rs](ethernet.rs), which checks and answers
  three ARP probes per cycle and handles neighbor resolution.
* `AVH-GERDA-SMSC911X-UDP-PASS` runs [the stock glibc client](ethernet-guest.c)
  against the same private link. Each module load must exchange 80 datagrams
  in bursts of four, with 20 lengths from 1 to 1,472 bytes. Each side checks
  the distinct sequence and every payload byte. The peer verifies the IPv4
  and UDP checksums and replies with transformed data. The test allows
  reordering within a burst, checks the carrier and packet counters, requires
  zero drops and errors, unloads the modules, verifies device removal and
  repeats after loading a fresh PHY stack. No host interface or listener is
  used.

## Machine selection and memory

The 3.14.19 machine descriptor at ARM Image offset `0x5ade70` names
`Panasonic GERDA-C (Device Tree)` and matches `panasonic,gerdac-hwe`.
[gerda-machine.c](gerda-machine.c) supplies the same Linux Hardware field.
The ARM defaults call `irqchip_init()`, `of_clk_init()` and `timer_probe()`.
The OF core populates platform devices. The descriptor leaves secondary
CPU startup, restart, the vendor cache alias and board pin setup unset.
Its PL310 auxiliary fields are zero so ARM skips L2X0 initialization.

The pinned 3.14.19 `include/linux/platform_device.h` and
`include/linux/device.h` put the ARM32 platform probe at offset zero
and the embedded OF match table pointer at byte 40. Linux 6 adds
`probe_type` and moves the match pointer to byte 44. The test follows
these pointers for the stock driver objects at `0x5d8554`, `0x5d8660`
and `0x5da0c8`. It also checks the registered Linux 6 fixed-clock wrapper
from `CLK_OF_DECLARE`, which calls the setup routine and marks the node
initialized.

The stock 3.14.19 GIC translator at `0x1ebf40` and Linux 6.18.71's
`gic_irq_domain_translate()` agree on these hardware IRQs. Linux allocates
virtual IRQ numbers separately.

| Source | Interrupt cells | Hardware IRQ | Trigger |
| --- | --- | ---: | --- |
| Cortex-A9 TWD | `1 13 0x104` | 29 | Level high |
| MN-UART | `0 101 1` | 133 | Rising edge |
| MN-SIOEXT TX | `0 102 4` | 134 | Level high |
| MN-SIOEXT RX | `0 103 4` | 135 | Level high |
| Backup-off | `0 90 1` | 122 | Rising edge |
| SMSC911x | `0 92 4` | 124 | Level high |
| I²C channel 3 | `0 112 4` | 144 | Level high |
| USB device ports | `0 128 4`, `0 133 4` | 160, 165 | Level high |
| USB SDMAC | SPI 143–146 | 175–178 | Level high |
| VPU | `0 201 4` | 233 | Level high |
| ISC | SPI 203, 204, 221–223 | 235, 236, 253–255 | Level high |

Only the first four entries are present in the stock tree. Both kernels
translate the other 15 interrupt specifiers in the ARM test. See the
[platform records](../GAPS.md#interrupt-numbers) for the numbering.
The PIO USB nodes omit SDMAC. All nine added nodes are checked for
disabled status. None supplies a clock or a memory reservation.

[gerda-linux6.dtsi](gerda-linux6.dtsi) amends the verified 8.11 tree.
The 3,869-byte derived FDT retains the boot arguments, the sole `cpu@1`,
both stock clock rates, the GIC and all device resources. Its boot CPU
field is 1, matching that node. It drops the empty memory placeholder and
duplicate legacy phandle properties, normalizes the RAM node name, sets
GIC address cells to zero and selects MN-UART as `serial0:115200n8`.
The input has an empty reserve map, no reserved-memory node and no ARM
machine reserve callback. No additional carveouts are inferred.

The test executes the stock zImage register moves at `0x38..0x40`,
`0xa0..0xa4` and `0x210..0x218`. The 8.11 decompressor takes its
destination from r3 and preserves r2 around decompression. The Linux 6
build uses `CONFIG_AUTO_ZRELADDR` and an external DT in
r2. Its compressed `head.S` rounds the PC down to 128 MiB before checking
the DT. With the original tree, PCs at `0xa8000000` and `0xaf000000` select
`0xa8000000`, skipping the first 32 MiB. The derived tree supplies
`linux,usable-memory-range` for the stock 156 MiB bank. All three tested
PCs, including `0xa6000000`, then select `0xa6000000`. These bounded tests
leave the actual bootloader's arguments and load addresses unverified.
Keep the derived files in the lab. The checker never appends a DT to the
kernel or modifies an AVH.

### Direct root boot on VExpress

[gerda-boot-vm.dtsi](gerda-boot-vm.dtsi) selects the Gerda descriptor
first in a separate VM fixture. QEMU offers two A9 cores so ARM's
`__fixup_smp` sees an SMP system. The checker verifies the VExpress
`bootloader` and `smpboot` locations with `info roms` and checks the
`0x48000000..0x49ffffff` SRAM window with `info mtree` while paused. It then
starts CPU 1 at the emulated bootloader and CPU 0 at the parked-core stub.
The guest exposes only `cpu@1` and verifies that its logical CPU 0 resolves
to that node. The VM translates the RAM window to `0x60000000` and caps
256 MiB of backing RAM to 156 MiB. It uses the VExpress GIC, 100 MHz TWD,
SP804 clocksource and PL011 diagnostic console. The real tree uses a
50 MHz TWD and the Gerda 100 MHz clocksource.

The root test supplies `ro init=/bin/sh` and a second console to keep the
boot observable. Linux 6.18.71 logs a missing `rdinit=/init` when checking
the empty initial filesystem, then mounts the requested device 31:1.
The test requires a successful read-only root mount and guest checks
after that message. Physical timer delivery, pin setup and UART output
remain unverified.

## Evidence and limits

Offsets below refer to the uncompressed stock ARM image, loaded at
`0xc0008000`. These are observation points for bounded comparisons. The
new drivers resolve addresses and interrupts through Linux resources.

| Device | Stock observations | Port coverage |
| --- | --- | --- |
| Gerda timer | Init `0x5953e0`, five writes at `0x595464..0x59550c`, sampled read `0x12ee4`, scheduler read `0x12f3c` | 100 MHz chained 16-bit counters, 32-bit inverted result with retry on borrow, scheduler and clocksource registration. The Cortex-A9 TWD clock event and GIC use upstream support. |
| MN-UART | Probe `0x2150c8`, output `0x214920`, input `0x214b48`, divisor `0x2144d4/0x2144e0` | ttyS0 via serial8250, eight-byte FIFO, unbanked divisor, shared LCR/MCR and mixed byte/word accesses. Tests cover ten data patterns and the stock port verification callback at `0x215ab8`. The pinned `panasonic,mn-uart` binding uses PIO. The separate SDMA binding is outside this port. |
| MN-SIOEXT | Operations table `0x4659cc`, probe `0x2168b0`, tty descriptor `0x5d863c`, start/stop `0x2158f0/0x2157f4`, termios `0x215bdc`, IRQ and timeout `0x216134/0x2166a0` | Dedicated serial-core ttySM0, major 4 minor 128, 64-byte FIFO, named RX/TX IRQs, 1 ms timer, forced flow control. The port clock is half of PCLK. Tests cover start, stop, TX-empty, error acknowledgements, seven line formats and sixteen baud rates on each of three simulated revision values. |
| MN-NOR | Probe `0x240a84`, read `0x240a34`, mapped aperture `0x240e74` | Read-only 64 MiB ROM view, partition layout from the original DT, requires a preconfigured memory aperture with SquashFS magic at `0xb90000`. The logical read granularity is one byte. Controller setup, program and erase have separate ARM tests and are off by default. Flash recovery is unverified. |
| SMSC911x | Init `0x595564`, device `0x5cccf0`, resources `0x5ccde0`, platform data `0x5cce18` | Non-DT device 0, 16-bit, unshifted, active-high push-pull IRQ, unspecified PHY interface and no MAC override. The upstream driver uses these settings on QEMU's LAN9118. |
| GPIO | Resource `0x5ccbd0`, probe `0x1f0124`, sample `0x1efeac`, direction `0x1efef4`, output latch `0x1eff6c`, output mode `0x1effe4`, input mode `0x1f0084` | All 195 lines, both directions, input and output data paths, setting and clearing each output bit. Tests compare the register helpers with stock callbacks. GPIO ownership and physical signal effects remain unknown. |
| Outer cache | Early map `0x595398`, init `0x595088`, sync `0x12980`, queue `0x129d0/0x12a68`, ranges `0x12bdc`, invalidate `0x12e4c`, clean `0x12e38`, flush `0x12e24` | Compare the early mapping descriptor, four controller start cases, all four queue slots, retried transactions, delayed completion, sync, flush-all and 57 range operations. No physical cache coherency test. |

The SMSC resource `0x9c041804..0x9c041950` lies inside the second NOR
resource and is an indirect bridge, not the chip's register file. The tree
has a disabled node for it with interrupt ID 124 (see [GAPS.md](../GAPS.md));
that node selects the stock bridge operations added to the private copy of
`smsc911x.c`. The explicit VExpress node uses the same register and FIFO
routines. The final half-word access goes to QEMU at `0x4e000000` with
a platform-mapped IRQ and supply references. The upstream 6.18 driver reads firmware properties before
platform data, so the port supplies matching width and IRQ properties.
The fixture rejects DT overrides of bus width, shift, PHY or MAC settings
before registering the child. This keeps the VExpress defaults from taking
priority over the Gerda settings.
The NOR driver checks all four windows, chip type, chip-select count,
partition order and geometry before mapping the read-only aperture.
The stock probe looks up `mx66l51235f` at `0x466dec`. Its descriptor at
`0x5da154` gives 16,384 sectors of 4 KiB and a 256-byte page. The instructions
at `0x240d18..0x240dd0` scale the geometry by a controller value. Only
multiplier 1 matches the 64 MiB window in the pinned tree. The ARM test
supplies this value without reading the controller. The layout follows
`include/linux/mtd/mtd.h` and `drivers/mtd/mtdchar.c` in the pinned 3.14.19
sources. The port reports the geometry through the MTD interface and
keeps `MTD_ROM` and `MTD_NO_ERASE` by default. The optional program and
erase paths require additional register mappings and refuse VExpress.
The [header policies](../GAPS.md#nor-mn-boardgerda-norc) gate console
output and external USB hubs. Physical controller state is unverified.

The stock machine supplies the GPIO resource at `0x9c016000..0x9c01609f`.
There is no GPIO node in the original device tree. The stock output-direction routine
ignores the requested initial level. The Linux wrapper first runs the stock
output-latch sequence to honor that value, then runs the stock direction
sequence. These two sequences are tested individually. The wrapper's extra
preload has not been tested electrically. The board file's pin writes run
at probe. The chip takes base 0 as in 8.11. A disabled
`panasonic,gerdac-gpio` node also carries interrupt ID 122. The driver
releases GPIO 150 once after masking that interrupt and again on restart. See [the gap list](../GAPS.md).

The temporary DT disables the VExpress PSRAM device and leaves the
`0x48000000` page to QEMU's parked-core code. Separate SRAM pages at
`0x48001000`, `0x48002000` and `0x48003000` back MN-UART, MN-SIOEXT and GPIO.
The serial fixtures only return transmitted bytes with `TIOCM_LOOP` set.
The guest delivers three simulated interrupts through the Linux IRQ
handlers. The physical tree identifies GIC ID 133 as rising edge and
TX 134 and RX 135 as level high. The simulated revision is 1 and
MN-SIOEXT retains its 1 ms progress timer. In loopback the MN-SIOEXT fixture connects RTS to the emulated
GPIO 81 input. Clearing RTS raises that input and pauses normal transmission.
The fixture does not deliver physical serial IRQs.
The loopback tests keep the console on ttyAMA0.

The QEMU-only `avh-vexpress-v2p-ca9.dts` includes the upstream CoreTile tree.
QEMU 11.2 models the [A9 private timer](https://github.com/qemu/qemu/blob/v11.2.0/hw/timer/arm_mptimer.c#L56-L60)
at 100 MHz with its reset prescaler. Supplying this clock avoids calibrating
against five scheduler ticks at boot. QEMU's `info mtree` shows no SP810 at
`0x10001000`. Its `info qtree` reports both timer inputs at 1 MHz for the
[SP804 devices](https://github.com/qemu/qemu/blob/v11.2.0/hw/timer/arm_timer.c#L364-L367)
at `0x10011000` and `0x10012000`. The VM tree disables the absent controller
and connects the existing 1 MHz reference directly, retaining the APB clock
and IRQ assignments. These rates apply only to the emulator.

The checker prefers the VM DTB and also accepts a standalone build with only
`vexpress-v2p-ca9.dtb`. All four boots must use the SP804 clocksource and
deliver private timer interrupts to each online CPU. With the VM DTB,
timer calibration and SP810 supplier warnings fail the test.

The three L2 resources share the same physical base. The driver maps their
common first page once and uses relaxed I/O to avoid recursively dispatching
the outer-cache write barrier. Commands use 128-byte lines on the ends of
each range and power-of-two address masks for full MiB regions. The queue
completion flag is selected by bits 9 and 8 of the submission result.
This differs from the upstream UniPhier controller's fixed status register.
The stock queue waits for hardware completion, so the tests bound instruction
counts and simulate both busy and accepted status. The stock drain reads use
an uncached alias of the first physical RAM page at virtual `0xfe000000`.
The comparison checks the descriptor, without installing page tables.
The live alias, shutdown, resume and DMA coherency remain unverified.

The MN-SIOEXT probe in 8.11 also reads silicon revision at `0x9c010344` and
maps the GPIO bank at `0x9c016000`. Its transmit path at `0x2163dc..0x216424`
reads GPIO 81 at offset `0x40 + 4 * (81 / 32)`, bit 17. The physical port
reads only that word and the revision word outside its DT resource.
The ARM comparison checks this bit in four sample words and checks all
64 combinations of `INPCK`, `BRKINT`, `PARMRK`, `IGNPAR`, `IGNBRK` and
`CREAD` against `0x215e98..0x215f18`. The status-mask overrun bit is 4.
The FIFO acknowledgement uses bit 6. Revision 1 uses
the fractional correction table at `0x465a38`. Its integer candidate replaces
the intermediate numerator at `0x215d5c` before the next four candidates.
The port preserves this detail and bounds waits for busy hardware. It uses
Linux 6.18's generic port type because the old private type number 107 now
belongs to another UART. Physical IRQ delivery and timing, sustained transfers,
Bluetooth firmware download and actual phone connections remain unverified.

The tree's sole CPU node is `cpu@1`. Its populated RAM entry gives 156 MiB
at `0xa6000000`. A VExpress CPU configuration does not authorize bringing up
other cores on the receiver. Remaining board dependencies include bootloader
handoff, platform setup at `0x595230`, L2 coherency and GPIO effects on the board, and
other peripherals outside the tree. The old
`extra/vpu.ko` exports a character-device interface with private ioctl, mmap,
DMA and interrupt handling. The old `panasonic_udc.ko` implements endpoint
zero, SDMAC and device-specific USB interrupts. Neither device has a binding
in the extracted DT. Upstream VExpress peripherals cannot prove those ABIs,
and the 3.14 modules cannot be loaded as 6.18 drivers.
