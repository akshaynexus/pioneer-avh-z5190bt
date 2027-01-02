# Stock 8.11 behaviour the Linux 6.18 ports lacked

Each section records what the stock 3.14.19 code does that the port did not,
what was added, how it is compared and what the binary cannot settle.
Stock names come from the symbol table inside the pinned kernel image
([kallsyms.rs](kallsyms.rs)). [difflab.rs](difflab.rs) runs stock and port ARM
code side by side in Unicorn on modelled registers.

A driver stays listed as partial while any item is open or can only be closed
on the board.

## Interrupt numbers

The port treated the 8.11 platform interrupt numbers (SMSC 124, backup-off
122, I²C 144, UDC 160/165 and 175–178, VPU 233, ISC 235/236 and 253–255) as untranslatable. The binary settles
them. `gic_of_init` passes `irq_start = -1` to `gic_init_bases`, which then
takes `hwirq_base = 16`. The Gerda machine descriptor has `nr_irqs = 0`, so
`arch_probe_nr_irqs` reserves Linux IRQs 0 to 15 and the GIC receives the next
block from 16. Each legacy number therefore equals its GIC interrupt ID, and a
6.18 device tree names it as SPI `number - 32`. Where the stock code requests
no trigger type, `gic_dist_init` leaves the SPI level, active high.

This identifies the interrupt line. Whether the physical peripheral drives it
is not visible in the binary.

## nor-mn (`board/gerda-nor.c`)

Stock: `mn_nor_probe`, `mn_nor_read`, `mn_nor_write`,
`mn_nor_unaligned_write`, `mn_nor_erase`, `mn_nor_get_usb_hub`.

| Gap | State |
| --- | --- |
| Controller setup: width register, RDID, erase opcodes, address mode | added |
| Program: 8-byte padded units and aligned 32 to 256-byte bursts | added, opt-in |
| Sector erase and whole-chip erase with sleeping poll | added, opt-in |
| `header` partition flags for the debug UART and external USB hubs | applied to 8250 console output and non-root hub detection, also exposed in sysfs; opt-in `gerda_nor.force_console=1` overrides retail console gating |
| Suspend and resume | none in stock |
| Two other chips in `mn_nor_ids` | not added: the pinned device tree names `mx66l51235f` only |
| `/data`, pairing, log and splash partitions without boot-image access | added as `gerda_nor.data_writable=1` |

Program and erase need `gerda_nor.writable=1`. Stock always permits them. The
default stays read-only because the flash holds the boot image and the mounted
root. `gerda_nor.data_writable=1` allows both only from `0x2010000`, the end of
the rootfs partition, and returns `-EROFS` below it without touching the
controller. That covers the ext4 `/data`, the Bluetooth records in `header`,
the error log and the splash image. `rom_update` writes its update request to
`mtdblock0`, so it needs full access. The data mode blocks it. `nor-reference.rs` matches the setup sequence, 196 program calls across
alignments and lengths and 16 erase requests with delayed completion, register
by register. The port bounds every wait; stock loops forever.

The 8.11 serial console at Image+0x21913c and USB hub probe at +0x25b7c4
use independent header words. The [Linux 6 hooks](board/gerda-policy.patch)
leave ordinary tty output and the root hub alone. Early console output is on
and external hubs are off until the NOR probe reads the words at header
offsets 0x7000 and 0x6000. All four flag pairs run in the ARM test. VExpress
keeps its original policies. Chip responses, erase timing and aperture
coherency after programming still need physical checks.

## gpio-gerdac (`board/gerda-gpio.c`)

Stock: `gerdac_gpio_*`, the pin setup in `gerdac_init_machine`,
`backupoff_init`, `backupoff_irq_handler` and `gerdac_restart`.

| Gap | State |
| --- | --- |
| Lines numbered 0 to 194 (`gpio_chip.base = 0`) | added |
| Binding to the physical bank and select word | added, DT node disabled |
| Backup-off interrupt: release GPIO 150 and stay there | added, optional DT interrupt |
| Restart releases GPIO 150 | added |
| Suspend, resume, shutdown, pin mux callbacks | none in stock |

`CDP-IC`, `funcmng`, `libbt_stack.so` and `libiPod_cp_dio.so` export numbered
lines through `/sys/class/gpio`. An earlier version of this note said no stock
program does. `CONFIG_GPIO_SYSFS_LEGACY` now provides those files, and the
board guest drives line 144 through them. The power latch cannot be exported.
The board check compares the handler's writes with the
first pass of the stock loop. The Linux handler masks its interrupt and
releases the latch once under the GPIO lock. It returns even if power stays
on. Restart uses the output write already compared for all 195 lines.
Unverifiable without the board: what each pin drives, whether releasing the
latch removes power and the backup-off signal's electrical timing.

## smsc911x board setup (`board/gerda-smsc911x.c`, `board/smsc911x-gerda.h`)

Stock: the platform device registered at `+0x595564`, the built-in driver's
`gerdac_smsc911x_ops` (`reg_read`, `reg_write`, `rx_readfifo`,
`tx_writefifo`). Its probe installs these unconditionally. It has no suspend
or resume callbacks and the platform file adds no reset or clock setup.

| Gap | State |
| --- | --- |
| Indirect 16-bit bridge at `+0x130..+0x148`: direction, address, data, start and busy poll | added as an ops table, selected by the board node |
| FIFO transfers through the same bridge under the driver lock | added |
| Physical resource and interrupt (ID 124) | added, DT node disabled |
| NOR driver claiming the page that holds the bridge | fixed: it maps the page without claiming it |

[The bridge replay](board/smsc-reference.rs) matches the return values,
locks, register widths and delays of 234 stock ARM transfers. Both drivers
skip the data register and return zero for a half-word if the tenth poll is
the first idle sample. A bridge that is still busy at that point follows
the separate stock delay and read path.

[The board check](board/check.sh) uses the same Gerda register and FIFO
callbacks on the 16-bit VExpress LAN9118. Only the last half-word access
is translated to the virtual chip. The guest sends 80 UDP datagrams and
checks 80 replies on each of two complete module loads. Clearing the receive
interrupt after an empty FIFO sample could strand the last frame of a burst.
The Gerda poller now reads the queue again before relinquishing it. With
the same guest, eight paired boots completed five full runs before the
fix and eight after it. This test has no external network route.

The physical bridge responses, bus timing and electrical interrupt polarity
still need measurement on a board. The physical device tree stays disabled.


## MN serial and I²C

The 8250 probe at Image+0x2150c8 checks for the separate
`panasonic,mn-uart-sdma` binding. The pinned tree selects `panasonic,mn-uart`.
The PIO path and SIOEXT flow control are exercised in the
[board tests](board/README.md). Physical pin routing and sustained transfer
timing are still unmeasured.

The [channel 3 adapter](i2c/README.md) now accepts the stock FIFO reset,
rate set and rate read requests. Only the MN algorithm supplies the new
callback. The ARM reference compares 89 control calls as well as normal
transfers and verifies the 25 MHz input clock (`pclk / 4`) across the stock
FDT (`pclk = 100 MHz`), Linux 3.14 `i2c_mn_set_busrate`, and Part 0 ROM
(`0x20d19b8c`, 100 kHz table `(250, 118, 118, 7)` and boot clock-gate
`0x9c010090 = 0xafe2`). The base derived tree supplies SPI 112 while the
opt-in [bench overlay](board/gerda-linux6-bench.dtsi) supplies the
`fixed-factor-clock` (`pclk / 4`) provider, keeping the adapter disabled
until physical pin routing, MFi bus timing, and CPU 0's `0x2017913c`
reset interaction can be confirmed on a bench.

## Additional board bindings

The [derived tree](board/gerda-linux6.dtsi) describes both PIO USB ports,
ISC notifications, VPU, and PCM resources from the stock platform records,
and the opt-in [bench overlay](board/gerda-linux6-bench.dtsi) wires all
four `no-map` `reserved-memory` regions proven jointly from Part 0 ROM and
stock 3.14 modules:
- `0x00104000` (`16 KiB`): ISC control + dual 8,172-byte FIFOs (WB-WA Shareable on both CPUs; `peer.c` now uses `MEMREMAP_WB`).
- `0xa2000000` (`6 MiB`): ISC shared page pool (WB-WA Shareable on both CPUs; `memory.c` now uses `MEMREMAP_WB`, cacheable `remap_pfn_range`, exact 6 MiB validation, and IRQ-safe spinlock around `control->lock[1]`).
- `0xa53a0000` (`0x2fc000` B): VPU aligned video memory (`vpu.c` enforces `of_device_is_available` and clears pointers on teardown; clock gate `+0x1010` mask `0x180`, reset no-op, and IRQ 233 ACK verified against `vpu.ko`).
- `0xa5a00000` (`4 MiB`): Audio DMA pool (`3 × 1 MiB` playback + `2 × 512 KiB` capture, uncached on both CPUs; byte-exact with Part 0 `0x20670a40..0x20670a77` and `gerda_pcm.ko`).

Their nodes all stay `status = "disabled"` until bench verification. The
two USB ports share global controls with CPU 0; `panasonic_hw.c` remains
PIO-only because CPU 0 owns copy engine `0x612d0000` and RMWs SDMAC global
`0x9c005050` without a cross-CPU lock. The [board driver](board/gerda-controls.c)
reserves the nine individual USB/VPU control words under a mutex; CPU 0's
concurrent runtime RMW access to seven of those words and physical timing
remain unverified on hardware.

## Part 1 kernel & DTB slot fit

Part 0 does not decompress LZO (`0x1f02c00..0x1f04614` is Linux 3.14's
standard self-decompressing `zImage` stub). The built Linux 6.18.71 GZIP
`zImage` (`3,494,248` B) fits inside stock Part 1's `3,522,048` B kernel
slot (`+27,800` B spare, zero MAP changes; XZ gives `~615 KiB` spare).
Those sizes are from the previous build. With GPIO sysfs and the USB host the
same `zImage` is `3,501,024` B, which leaves `21,024` B.
The full `gerda-linux6.dtb` (`3,869` B) exceeds the `2,560` B Entry 1 slot,
so [gerda-linux6-min.dtsi](board/gerda-linux6-min.dtsi) builds a trimmed
bring-up DTB (`2,520` B, `boot_cpuid_phys = 1`, `serial0` stdout alias,
`linux,usable-memory-range = <0xa6000000 0x09c00000>`, 40 B spare) that
fits Entry 1 without altering the Part 1 MAP or enabling
`CONFIG_ARM_APPENDED_DTB`. `cargo run -- linux6-pack-dry-run` packages and
verifies a dry-run container exclusively under `out/linux6-dry-run/` with
`DO-NOT-FLASH.txt` (`hardware_validated: false`, `recommended_for_usb: false`).
On retail units where NOR header `+0x7000 != 0xa55a5aa5`, passing
`gerda_nor.force_console=1` keeps `ttyS0` kernel console active after NOR
probe while keeping stock gating as the default. Physical Gerda-C boot remains
a bench bring-up item.

The minimal tree has no USB, ISC, VPU, PCM, I²C, GPIO or Ethernet nodes, so a
kernel using it cannot run the 8.11 interface. [full-boot.sh](board/full-boot.sh)
builds a second `zImage` with `CONFIG_ARM_APPENDED_DTB` and
[the complete tree](board/gerda-linux6-full.dtsi) behind it. The result is
`3,505,858` B, `16,190` B under the slot, still with gzip. A QEMU boot with a
different tree in r2 confirms the appended one is used. The ordinary build and
both pinned trees are unchanged. No packager accepts this image yet.

## USB host (`usb/ehci-panasonic.c`, `usb/hub-gerda.h`)

Stock: `panasonic-ehci`, built into `ehci-hcd.ko`, and Panasonic's changes to
the 3.14 hub driver. `inventory.sh` used to count this as upstream.

| Gap | State |
| --- | --- |
| Power, clock, PHY and reset sequence, pins 88 and 89, shutdown | added, 576 ordered accesses match stock |
| Capability offset, built-in TT, two bus words after setup | added, compared with stock |
| Same module name for `funcmng`'s `rmmod` and `insmod` | kept |
| `port_ctrl`, `port_status` and `oc_ind` on the root hubs | added |
| Port stays off after `port_ctrl` or an over-current event | added: 8.11 removed upstream's automatic re-power |
| `port_reset` | not added: no 8.11 program refers to it |
| Shared words with the device controller and VPU | one owner in `gerda-controls.c`, all 576 start and stop orders tested |
| Device tree nodes, SPI 127 and 132 | added to the full tree only |

Descriptors and payloads need the L2 callbacks below. The driver refuses to
bind without them. Over-current has no virtual source, so its record and the
power-off path are compiled and reviewed but never triggered.

## System cache (`board/gerda-l2.c`)

The cache at `0x610c0000` is Panasonic's own, not an L2C-310. CPU 0 enables it
before Linux starts (Part 0 `0x20100430..0x201004b0`). The port had the
maintenance routines but attached nothing, so every DMA buffer would have been
stale. An early initcall now attaches them on the board. It never resets or
enables the cache and refuses to attach if CPU 0 left it off. `gerda_l2=off`
skips it for isolation. The routines match stock in the register lab. Real
coherence can only be shown on the board.

## Root filesystem ([rootfs/](rootfs/README.md))

Linux 6 builds several formerly built-in drivers as modules, among them ext4,
FAT, USB storage, ALSA PCM, I²C and Ethernet. The stock `/init` would leave
them out. The new one loads them. funcmng and the updater are untouched.
