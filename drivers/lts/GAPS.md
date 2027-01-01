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
| `header` partition flags for the debug UART and external USB hubs | applied to 8250 console output and non-root hub detection, also exposed in sysfs |
| Suspend and resume | none in stock |
| Two other chips in `mn_nor_ids` | not added: the pinned device tree names `mx66l51235f` only |

Program and erase need `gerda_nor.writable=1`. Stock always permits them. The
default stays read-only because the flash holds the boot image and the mounted
root. `nor-reference.rs` matches the setup sequence, 196 program calls across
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

No stock program or library refers to `/sys/class/gpio`, so the legacy sysfs
interface stays off. The board check compares the handler's writes with the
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
transfers. The derived tree supplies SPI 112 but leaves the adapter disabled
until the effective 25 MHz input clock and pins can be confirmed.

## Additional board bindings

The [derived tree](board/gerda-linux6.dtsi) describes both PIO USB ports,
ISC notifications and VPU resources from the stock platform records. Their
nodes, the ISC memory service and PCM all stay disabled. The stock DT
does not establish exclusive ownership of the shared-memory pools. The
two USB ports use the same global controls. The [board driver](board/gerda-controls.c)
now reserves their nine individual words, starts USB on first use and
stops it on last release. The video clock shares one of those words
under the same mutex. The host replay tests both port orders and video
clock updates, including partial reservation failures. The controller's
own access to these words and physical timing remain unverified.
