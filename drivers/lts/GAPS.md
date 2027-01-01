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
122, I²C 144, UDC 160/175/176, VPU 233) as untranslatable. The binary settles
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
| `header` partition flags for the debug UART and external USB hubs | read and reported in sysfs |
| Suspend and resume | none in stock |
| Two other chips in `mn_nor_ids` | not added: the pinned device tree names `mx66l51235f` only |

Program and erase need `gerda_nor.writable=1`. Stock always permits them. The
default stays read-only because the flash holds the boot image and the mounted
root. `nor-reference.rs` matches the setup sequence, 196 program calls across
alignments and lengths and 16 erase requests with delayed completion, register
by register. The port bounds every wait; stock loops forever.

Open: the policies behind the two flags live in the stock 8250 and USB core and
are not reproduced. Unverifiable without the board: controller reply timing,
what the chip answers, erase duration, and aperture coherency after program.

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
stock loop; restart uses the output write already compared for all 195 lines.
Unverifiable without the board: what each pin drives, whether releasing the
latch removes power and the backup-off signal's electrical timing.
