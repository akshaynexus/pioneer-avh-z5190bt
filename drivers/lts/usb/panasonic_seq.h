/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef AVH_PANASONIC_SEQ_H
#define AVH_PANASONIC_SEQ_H

/* Keep the individual bus transactions visible to the RAM comparison.
 * Banks are indices in the DT reg array, not physical addresses.
 */
enum pan_bank { PAN_UDC, PAN_PHY, PAN_SYS, PAN_RST, PAN_PINS, PAN_BANKS };

struct pan_io {
	void *ctx;
	unsigned int (*read)(void *ctx, enum pan_bank bank, unsigned int reg);
	void (*write)(void *ctx, enum pan_bank bank, unsigned int reg, unsigned int val);
};

static inline void pan_update(const struct pan_io *io, enum pan_bank bank,
			      unsigned int reg, unsigned int clear, unsigned int set)
{
	unsigned int val = io->read(io->ctx, bank, reg);

	io->write(io->ctx, bank, reg, (val & ~clear) | set);
}

/* panasonic_deactivate, .text+0xeec..0xfcc, both before probe and on remove. */
static inline void pan_deactivate(const struct pan_io *io)
{
	pan_update(io, PAN_SYS, 0x0c, 0x1000, 0);
	pan_update(io, PAN_SYS, 0x80, 0x10, 0);
	pan_update(io, PAN_SYS, 0, 0x2000, 0);
	pan_update(io, PAN_SYS, 0x80, 2, 0);
	pan_update(io, PAN_RST, 4, 0x8000, 0);
	pan_update(io, PAN_RST, 0, 0x40, 0);
}

/* panasonic_plat_probe, .text+0x1b3c..0x1f64. Do not combine adjacent
 * changes to the same register. The 8.11 driver reads it again each time.
 */
static inline void pan_activate(const struct pan_io *io)
{
	pan_update(io, PAN_SYS, 0x0c, 0, 0x20);
	pan_update(io, PAN_SYS, 0x80, 0, 1);
	pan_update(io, PAN_RST, 4, 0, 0x800);
	pan_update(io, PAN_RST, 0, 0, 4);
	pan_update(io, PAN_RST, 0, 0, 8);
	pan_update(io, PAN_SYS, 0x0c, 0, 0x40);
	pan_update(io, PAN_SYS, 0x80, 0, 8);
	pan_update(io, PAN_RST, 0, 0, 1);
	pan_update(io, PAN_RST, 0, 0, 2);
	pan_update(io, PAN_SYS, 0, 0, 0x2000);
	pan_update(io, PAN_SYS, 0x80, 0, 2);
	pan_update(io, PAN_SYS, 0x0c, 0, 0x1000);
	pan_update(io, PAN_SYS, 0x80, 0, 0x10);
	pan_update(io, PAN_RST, 4, 0, 0x8000);
	pan_update(io, PAN_RST, 0, 0, 0x40);
	pan_update(io, PAN_SYS, 0, 0, 1);
	pan_update(io, PAN_SYS, 0x68, 0, 1);
	pan_update(io, PAN_RST, 4, 0, 0x80);
	pan_update(io, PAN_PINS, 4, 0x80, 0);
	pan_update(io, PAN_PINS, 0x0c, 0x1c0, 0);
	pan_update(io, PAN_PINS, 0x10, 6, 0);
}

/* panasonic_pullup, .text+0x1738..0x17fc. */
static inline void pan_link(const struct pan_io *io, int on)
{
	if (on) {
		pan_update(io, PAN_PHY, 0, 7, 0);
		pan_update(io, PAN_UDC, 0, 0, 0x100);
	} else {
		pan_update(io, PAN_UDC, 0, 0x100, 0);
		pan_update(io, PAN_PHY, 0, 0, 7);
	}
}

#endif
