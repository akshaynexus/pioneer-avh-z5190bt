/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef AVH_PANASONIC_SDMAC_H
#define AVH_PANASONIC_SDMAC_H
#include "panasonic_seq.h"

/* Register model of external DMA, separate from the UDC-internal FIFOs.
 * The sixth bank exists only in the replay bus. In stock panasonic_udc.ko,
 * port 0 uses SDMAC ch 6/7 (0x9c005280..0x9c0052ff, GIC 175/176 = SPI 143/144)
 * and port 1 uses ch 8/9 (0x9c005300..0x9c00537f, GIC 177/178 = SPI 145/146),
 * exceeding the copy-pasted 0x300-byte resource (which only worked via 4 KiB
 * page rounding). Part 0 ROM owns ch 0-5 & 29 and RMWs global +0x50 without a
 * cross-CPU lock, while Linux gerdac_mmc owns ch 10-15 (0x9c005380..0x9c0054ff).
 */
struct pan_sdma {
	const struct pan_io *io;
	unsigned int channel;
	unsigned int ep;
};

static inline unsigned int sdma_reg(const struct pan_sdma *s, unsigned int off)
{
	return 0x100 + 0x40 * s->channel + off;
}

static inline unsigned int sdma_read(const struct pan_sdma *s, unsigned int off)
{
	return s->io->read(s->io->ctx, PAN_BANKS, sdma_reg(s, off));
}

static inline void sdma_write(const struct pan_sdma *s, unsigned int off, unsigned int val)
{
	s->io->write(s->io->ctx, PAN_BANKS, sdma_reg(s, off), val);
}

/* .text+0x2a00, called by panasonic_start for both channels. */
static inline int pan_sdma_init(const struct pan_sdma *s)
{
	if (sdma_read(s, 0x10) & 0x10)
		return 1;
	s->io->write(s->io->ctx, PAN_BANKS, 8, 0);
	sdma_write(s, 0, (sdma_read(s, 0) & ~0x380u) | 0x80);
	sdma_write(s, 4, (sdma_read(s, 4) & 0xf0000) | 5);
	sdma_write(s, 0x14, ~0u);
	sdma_write(s, 0x18, s->channel & 1 ? 0x2000 : 0x2002);
	return 0;
}

/* panasonic_kick_dma +0x10f4 and panasonic_sdmac_start +0x2f8.
 * Model the first request on an unowned channel, with no descriptor
 * chaining. The fixed peripheral-side bus address is not a CPU pointer.
 */
static inline int pan_sdma_kick(const struct pan_sdma *s, unsigned int address,
				unsigned int count, int zero)
{
	const struct pan_io *io = s->io;
	unsigned int tx = s->channel & 1;
	unsigned int mask;

	if (sdma_read(s, 0x10) & 0x10)
		return 1;
	io->write(io->ctx, PAN_UDC, 0x1c, s->ep);
	if (tx) {
		io->write(io->ctx, PAN_UDC, 0x90, 0x30 | s->ep | (zero ? 0x8000 : 0));
		pan_update(io, PAN_UDC, 0x48, 9, 0);
		io->write(io->ctx, PAN_UDC, 0x44, 0x21);
	} else {
		pan_update(io, PAN_UDC, 0x4c, 4, 1);
		pan_update(io, PAN_UDC, 0xb8, 0, 2);
		io->write(io->ctx, PAN_UDC, 0x80, 0x30 | s->ep);
		io->write(io->ctx, PAN_UDC, 0x44, 0x13);
	}
	mask = sdma_read(s, 0x18);
	sdma_write(s, 0x18, 0);
	sdma_write(s, 0x20, (sdma_read(s, 0x20) & ~0x34u) | (tx ? 0 : 0x20));
	sdma_write(s, 0x24, (sdma_read(s, 0x24) & ~0x34u) | (tx ? 0x20 : 0));
	sdma_write(s, 0x2c, tx ? 0x10000000 : address);
	sdma_write(s, 0x14, ~0u);
	sdma_write(s, 0x18, mask);
	sdma_write(s, 0x30, count);
	sdma_write(s, 0x28, tx ? address : 0x10000000);
	io->write(io->ctx, PAN_BANKS, 0, 1u << s->channel);
	pan_update(io, PAN_UDC, 8, 0, 1u << s->ep);
	return 0;
}

/* panasonic_sdmac_cancel +0x23e4. */
static inline int pan_sdma_cancel(const struct pan_sdma *s)
{
	if (!(sdma_read(s, 0x10) & 0x10))
		return 1;
	s->io->write(s->io->ctx, PAN_BANKS, 0, 0x80000000u | (1u << s->channel));
	return 0;
}

/* panasonic_irq_dma +0x3128. Only the register side of the IRQ with
 * an empty request queue is covered. An OUT event without bit 13
 * leaves the channel selected for the next buffer.
 */
static inline int pan_sdma_irq(const struct pan_sdma *s, int owned)
{
	const struct pan_io *io = s->io;
	unsigned int tx = s->channel & 1;
	unsigned int status = sdma_read(s, 0x1c);

	if (!(status & (tx ? 0x2000 : 2)))
		return 1;
	if (owned) {
		io->write(io->ctx, PAN_UDC, 0x1c, s->ep);
		if (!tx) {
			unsigned int csr = io->read(io->ctx, PAN_UDC, 0x4c) & 0xffff;

			if (csr & 4)
				io->write(io->ctx, PAN_UDC, 0x4c, (csr & ~4u) | 1);
		}
		if (sdma_read(s, 0x1c) & 0x2000) {
			io->write(io->ctx, PAN_UDC, 0x44, 0);
			io->write(io->ctx, PAN_UDC, tx ? 0x90 : 0x80, 0);
			io->write(io->ctx, PAN_BANKS, 0x50, 0x80000000u | (1u << s->channel));
		}
	}
	sdma_write(s, 0x14, sdma_read(s, 0x14) | status);
	return 1;
}

/* panasonic_dma_stop +0x244c. Stops an owned endpoint's DMA state: if the
 * channel is active (owner bit 4 set), cancels the SDMAC channel; otherwise
 * detaches the UDC endpoint DMA registers and clears the owner byte.
 */
static inline unsigned int pan_sdma_stop(const struct pan_sdma *s, unsigned int owner)
{
	const struct pan_io *io = s->io;
	unsigned int tx = s->channel & 1;

	if ((owner & 0xf) != s->ep)
		return owner;
	if (owner & 0x10) {
		pan_sdma_cancel(s);
		return owner;
	}
	io->write(io->ctx, PAN_UDC, 0x1c, s->ep);
	io->write(io->ctx, PAN_UDC, 0x44, 0);
	io->write(io->ctx, PAN_UDC, tx ? 0x90 : 0x80, 0);
	return 0;
}
#endif
