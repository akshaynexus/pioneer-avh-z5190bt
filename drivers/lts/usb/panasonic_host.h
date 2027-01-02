/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef AVH_PANASONIC_HOST_H
#define AVH_PANASONIC_HOST_H

/* Board sequences of the 8.11 ehci-hcd.ko, which has ehci-panasonic.c
 * built in. Addresses are physical. Every step is a separate masked update
 * because stock reads each register again, even for adjacent changes.
 */
struct pan_host_io {
	void *ctx;
	unsigned int (*read)(void *ctx, unsigned int addr);
	void (*write)(void *ctx, unsigned int addr, unsigned int val);
	void (*sleep)(void *ctx, unsigned int ms);
};

struct pan_host_step {
	unsigned int addr, clear, set;
};

/* PHY words live in the same 0x30-byte windows that the UDC claims. */
#define PAN_PHY0	0x9c008000
#define PAN_PHY1	0x9c038000
#define PAN_PHY_TUNE	0x0fc00000	/* .init.text+0x2c4 and +0x350 */
#define PAN_PHY_LEVEL	0x04800000

/* .init.text+0x104..0x664 */
static const struct pan_host_step pan_host_power[] = {
	{ 0x9c01000c, 0, 0x40 },
	{ 0x9c010080, 0, 8 },
	{ 0x9c011014, 0, 0x800 },
	{ 0x9c011010, 0, 4 },
	{ 0x9c011010, 0, 8 },
	{ 0x9c011010, 0, 1 },
	{ PAN_PHY0 + 4, PAN_PHY_TUNE, PAN_PHY_LEVEL },
	{ 0x9c011010, 0, 2 },
	{ PAN_PHY1 + 4, PAN_PHY_TUNE, PAN_PHY_LEVEL },
	{ PAN_PHY0, 0, 1 },
	{ PAN_PHY1, 0, 1 },
	{ 0x9c010000, 0, 0x4000 },
	{ 0x9c010080, 0, 4 },
	{ 0x9c011014, 0, 0x4000 },
	{ 0x9c011010, 0, 0x20 },
	{ 0x9c010000, 0, 1 },
	{ 0x9c010068, 0, 1 },
	{ 0x9c011014, 0, 0x80 },
	{ 0x9c000004, 0x80, 0 },
	{ 0x9c00000c, 0x100, 0 },
};

/* .text.unlikely+0xe0..0x1f0, after the one millisecond wait. The common
 * clocks and both PHYs stay on for the device controller.
 */
static const struct pan_host_step pan_host_unpower[] = {
	{ 0x9c010000, 0x4000, 0 },
	{ 0x9c010080, 4, 0 },
	{ 0x9c011014, 0x4000, 0 },
	{ 0x9c011010, 0x20, 0 },
};

/* .text+0x1470..0x15c8, repeated by each port's probe. Pins 88 and 89 are
 * selected and driven. Stock resolves the addresses from _REG_FSEL,
 * _REG_GPOOE and _REG_GPODATA.
 */
static const struct pan_host_step pan_host_pins[] = {
	{ 0x9c01614c, 0x0000000f, 0 },
	{ 0x9c016088, 0, 0x1000000 },
	{ 0x9c01614c, 0x000000f0, 0 },
	{ 0x9c016088, 0, 0x2000000 },
};

static inline void pan_host_update(const struct pan_host_io *io,
				   const struct pan_host_step *step)
{
	unsigned int val = io->read(io->ctx, step->addr);

	/* The pin and PHY masks clear first, then set. */
	io->write(io->ctx, step->addr, (val & ~step->clear) | step->set);
}

static inline void pan_host_run(const struct pan_host_io *io,
				const struct pan_host_step *step, unsigned int n)
{
	while (n--)
		pan_host_update(io, step++);
}

#define PAN_HOST_RUN(io, steps) pan_host_run(io, steps, sizeof(steps) / sizeof((steps)[0]))

static inline void pan_host_start(const struct pan_host_io *io)
{
	static const struct pan_host_step enable = { 0x9c03b000, 0, 1 };

	PAN_HOST_RUN(io, pan_host_power);
	io->sleep(io->ctx, 1);
	pan_host_update(io, &enable);
}

static inline void pan_host_stop(const struct pan_host_io *io)
{
	static const struct pan_host_step quiet[] = {
		{ 0x9c00a140, 0x30, 0 },
		{ 0x9c03a140, 0x30, 0 },
	};

	PAN_HOST_RUN(io, quiet);
	io->sleep(io->ctx, 1);
	PAN_HOST_RUN(io, pan_host_unpower);
}

static inline void pan_host_port(const struct pan_host_io *io, unsigned int port)
{
	struct pan_host_step data = { 0x9c016068, 0x1000000U << port, 0 };

	PAN_HOST_RUN(io, pan_host_pins);
	pan_host_update(io, &data);
}
#endif
