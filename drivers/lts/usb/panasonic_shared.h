/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef AVH_GERDA_SHARED_H
#define AVH_GERDA_SHARED_H
#include "panasonic_seq.h"

/* The two controllers use the same global start/stop sequence. Only the
 * clock at 9c011010 is also touched by VPU. The efuse gate at 9c010004
 * belongs to VPU alone and is never requested by the USB path. The two
 * EHCI ports form one further user. Its own enable bits are disjoint from
 * the device controller's, so either may start or stop first.
 */
enum { PAN_USB0 = 1, PAN_USB1 = 2, PAN_USB = 3, PAN_VIDEO = 4, PAN_HOST = 8 };
static const struct pan_word {
	enum pan_bank bank;
	unsigned int reg, address, users;
} pan_words[] = {
	{ PAN_RST,  0,    0x9c011010, PAN_USB | PAN_VIDEO | PAN_HOST },
	{ PAN_RST,  4,    0x9c011014, PAN_USB | PAN_HOST },
	{ PAN_SYS,  0,    0x9c010000, PAN_USB | PAN_HOST },
	{ PAN_SYS,  0x0c, 0x9c01000c, PAN_USB | PAN_HOST },
	{ PAN_SYS,  0x68, 0x9c010068, PAN_USB | PAN_HOST },
	{ PAN_SYS,  0x80, 0x9c010080, PAN_USB | PAN_HOST },
	{ PAN_PINS, 4,    0x9c000004, PAN_USB | PAN_HOST },
	{ PAN_PINS, 0x0c, 0x9c00000c, PAN_USB | PAN_HOST },
	{ PAN_PINS, 0x10, 0x9c000010, PAN_USB },
};
#define PAN_WORDS (sizeof(pan_words) / sizeof(pan_words[0]))

/* The caller serializes entire sequences, including the read side of
 * every masked update. Never publish a user before all claims succeed. */
struct pan_domain {
	struct pan_io io;
	unsigned int users;
	int (*claim)(void *ctx, unsigned int i);
	void (*drop)(void *ctx, unsigned int i);
};

static inline void pan_drop_unused(struct pan_domain *d, unsigned int user, unsigned int end)
{
	while (end) {
		unsigned int mask = pan_words[--end].users;

		if ((user & mask) && !(d->users & mask))
			d->drop(d->io.ctx, end);
	}
}

static inline int pan_join(struct pan_domain *d, unsigned int user)
{
	unsigned int i;

	if ((user != PAN_USB0 && user != PAN_USB1 && user != PAN_VIDEO &&
	     user != PAN_HOST) || (d->users & user))
		return -EBUSY;
	for (i = 0; i < PAN_WORDS; i++) {
		unsigned int mask = pan_words[i].users;
		int rc;

		if (!(user & mask) || (d->users & mask))
			continue;
		rc = d->claim(d->io.ctx, i);
		if (rc) {
			pan_drop_unused(d, user, i);
			return rc;
		}
	}
	if ((user & PAN_USB) && !(d->users & PAN_USB)) {
		pan_deactivate(&d->io);
		pan_activate(&d->io);
	}
	d->users |= user;
	return 0;
}

static inline void pan_leave(struct pan_domain *d, unsigned int user)
{
	if (!(d->users & user))
		return;
	d->users &= ~user;
	if ((user & PAN_USB) && !(d->users & PAN_USB))
		pan_deactivate(&d->io);
	pan_drop_unused(d, user, PAN_WORDS);
}

static inline unsigned int pan_video_clock(struct pan_domain *d, int enabled)
{
	pan_update(&d->io, PAN_RST, 0, 0x180, enabled ? 0x180 : 0);
	return d->io.read(d->io.ctx, PAN_RST, 0);
}
#endif
