# Gerda-C board support for Linux 6.18.71

These built-in ARM drivers target the AVH-Z5190BT 8.11 device tree. They are
a development port. The QEMU test runs on VExpress and does **not** establish
that Linux can start on the physical receiver. Keep the flash contents intact.

## Reproduce the checks

Use a fresh, disposable 6.18.71 tree in a path without spaces. The parent
kernel build invokes `integrate.sh`. For a tree already configured with the
parent's ARM configuration, the standalone steps from the repository root are

```sh
drivers/lts/board/integrate.sh "$kernel"
make -C "$kernel" ARCH=arm LLVM=1 -j8 zImage arm/vexpress-v2p-ca9.dtb
drivers/lts/board/check.sh "$kernel" firmware/CVJ2791-G.avh "$report_dir"
```

`CONFIG_AVH_GERDA_DMA_ALIGN=y` selects 128-byte ARM DMA minimum alignment and
builds the outer-cache code. This changes the kernel layout, so rebuild
external modules against that same configuration. The option is off by
default outside the parent build. Neither GPIO nor cache registration is
enabled. Both are linked for instruction-level emulation.

The checker needs rustc, Unicorn 2, liblzo2, unsquashfs, cpio, gzip, GNU dd,
the kernel's dtc and qemu-system-arm with VExpress support. It writes the two
Gerda tree files, `registers.log` and `rom.log` to the report directory.
No proprietary image or disassembly is committed here.

* `AVH-GERDA-DTB-PASS` pins the 8.11 package, extracts the 2,520-byte FDT
  at offset `0x225ea00` and recompiles the decompiled DTS. The result must
  match every byte of the original FDT, including legacy phandles and both
  memory nodes. The following 40 bytes of package padding lie outside the FDT.
* `AVH-GERDA-TIMER-PASS`, `AVH-GERDA-UART-PASS`, `AVH-GERDA-SIOEXT-PASS`,
  `AVH-GERDA-GPIO-PASS` and optionally `AVH-GERDA-L2-PASS`
  run the actual linked ARM instructions in Unicorn. The harness loads the
  uncompressed 3.14.19 image from the pinned package and the new ARM Image.
  It compares MMIO offsets, access sizes, write values and selected return
  values using synthetic registers. It does not model order relative to other
  CPUs, physical timing, interrupt delivery, clock gating, pin muxes or RF.
* `AVH-GERDA-ROM-PASS` transplants only the NOR node into a temporary VExpress
  fixture. A read-only pflash file holds the original SquashFS at its board
  offset. The guest checks all seven MTD names and block write protection,
  mounts mtdblock1, runs BusyBox from that mount and compares it to an
  independently extracted copy. The remaining partitions are synthetic.
  The guest uses its own minimal initramfs and VExpress UART, GIC and timers.

## Evidence and limits

Offsets below refer to the uncompressed stock ARM image, loaded at
`0xc0008000`. These are observation points for bounded comparisons. The
new drivers resolve addresses and interrupts through Linux resources.

| Device | Stock observations | Port coverage |
| --- | --- | --- |
| Gerda timer | Init `0x5953e0`, five writes at `0x595464..0x59550c`, sampled read `0x12ee4`, scheduler read `0x12f3c` | 100 MHz chained 16-bit counters, 32-bit inverted result with retry on borrow, scheduler and clocksource registration. The Cortex-A9 TWD clock event and GIC use upstream support. |
| MN-UART | Probe `0x2150c8`, output `0x214920`, input `0x214b48`, divisor `0x2144d4/0x2144e0` | ttyS0 via serial8250, eight-byte FIFO, unbanked divisor, shared LCR/MCR and mixed byte/word accesses. Tests cover seven data patterns across five writable and seven readable indexes. Only the non-SDMA register path is covered. |
| MN-SIOEXT | Operations table `0x4659cc`, probe `0x2168b0`, tty descriptor `0x5d863c`, start/stop `0x2158f0/0x2157f4`, termios `0x215bdc`, IRQ and timeout `0x216134/0x2166a0` | Dedicated serial-core ttySM0, major 4 minor 128, 64-byte FIFO, named RX/TX IRQs, 1 ms timer, forced flow control. The port clock is half of PCLK. Tests cover start, stop, TX-empty, error acknowledgements, seven line formats and sixteen baud rates on each of three simulated revision values. |
| MN-NOR | Probe `0x240a84`, read `0x240a34`, mapped aperture `0x240e74` | Read-only 64 MiB ROM view, partition layout from the original DT, requires a preconfigured memory aperture with SquashFS magic at `0xb90000`. The logical read granularity is one byte. Write, erase, controller setup and flash recovery are excluded. |
| GPIO | Resource `0x5ccbd0`, probe `0x1f0124`, sample `0x1efeac`, direction `0x1efef4`, output latch `0x1eff6c`, output mode `0x1effe4`, input mode `0x1f0084` | All 195 lines, both directions, input and output data paths, setting and clearing each output bit. Tests compare the register helpers with stock callbacks. GPIO ownership and physical signal effects remain unknown. |
| Outer cache | Early map `0x595398`, init `0x595088`, sync `0x12980`, queue `0x129d0/0x12a68`, ranges `0x12bdc`, invalidate `0x12e4c`, clean `0x12e38`, flush `0x12e24` | Compare the early mapping descriptor, four controller start cases, all four queue slots, retried transactions, delayed completion, sync, flush-all and 57 range operations. No physical cache coherency test. |

The stock machine supplies the GPIO resource at `0x9c016000..0x9c01609f`.
There is no GPIO node in the device tree. The stock output-direction routine
ignores the requested initial level. The Linux wrapper first runs the stock
output-latch sequence to honor that value, then runs the stock direction
sequence. These two sequences are tested individually. The wrapper's extra
preload has not been tested electrically. The legacy backup-off and board
pin sequences are deliberately outside this GPIO driver.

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
reads GPIO 81 at offset `0x40 + 4 * (81 / 32)`, bit 17. The port reads only
that word and the revision word outside its DT resource. Revision 1 uses
the fractional correction table at `0x465a38`. Its integer candidate replaces
the intermediate numerator at `0x215d5c` before the next four candidates.
The port preserves this detail and bounds waits for busy hardware. It uses
Linux 6.18's generic port type because the old private type number 107 now
belongs to another UART. The IRQ and timer integration, sustained transfers,
Bluetooth firmware download and actual phone connections remain unverified.

The tree's sole CPU node is `cpu@1`. Its populated RAM entry gives 156 MiB
at `0xa6000000`. A VExpress CPU configuration does not authorize bringing up
other cores on the receiver. Remaining board dependencies include bootloader
handoff, platform setup at `0x595230`, safe L2 and GPIO attachment, and
other peripherals outside the tree. The old
`extra/vpu.ko` exports a character-device interface with private ioctl, mmap,
DMA and interrupt handling. The old `panasonic_udc.ko` implements endpoint
zero, SDMAC and device-specific USB interrupts. Neither device has a binding
in the extracted DT. Upstream VExpress peripherals cannot prove those ABIs,
and the 3.14 modules cannot be loaded as 6.18 drivers.
