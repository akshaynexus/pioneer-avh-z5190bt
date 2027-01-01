// SPDX-License-Identifier: GPL-2.0-only
/* Model ownership of every system word. Each USB power transition also
 * runs in board-test.c against writes captured from the stock ARM module.
 */
#include <assert.h>
#include <errno.h>
#include <stdio.h>
#include "panasonic_shared.h"

struct fixture {
	unsigned int claimed, values[PAN_WORDS], failure, writes;
};

static int claim(void *ctx, unsigned int i)
{
	struct fixture *f = ctx;

	assert(i < PAN_WORDS && !(f->claimed & (1U << i)));
	if (i == f->failure)
		return -EBUSY;
	f->claimed |= 1U << i;
	return 0;
}

static void drop(void *ctx, unsigned int i)
{
	struct fixture *f = ctx;

	assert(i < PAN_WORDS && (f->claimed & (1U << i)));
	f->claimed &= ~(1U << i);
}

static unsigned int *lookup(void *ctx, enum pan_bank bank, unsigned int reg)
{
	struct fixture *f = ctx;
	static const unsigned int base[PAN_BANKS] = {
		[PAN_SYS] = 0x9c010000, [PAN_RST] = 0x9c011010, [PAN_PINS] = 0x9c000000
	};
	unsigned int i;

	for (i = 0; i < PAN_WORDS; i++) {
		if (pan_words[i].bank != bank || pan_words[i].reg != reg)
			continue;
		assert(pan_words[i].address == base[bank] + reg);
		assert(f->claimed & (1U << i));
		return &f->values[i];
	}
	assert(0);
	return NULL;
}

static unsigned int read_word(void *ctx, enum pan_bank bank, unsigned int reg)
{
	return *lookup(ctx, bank, reg);
}

static void write_word(void *ctx, enum pan_bank bank, unsigned int reg, unsigned int val)
{
	struct fixture *f = ctx;

	*lookup(ctx, bank, reg) = val;
	f->writes++;
}

static void check(struct pan_domain *d, unsigned int before)
{
	struct fixture *f = d->io.ctx;
	unsigned int active = d->users & PAN_USB;
	unsigned int change = active && !(before & PAN_USB) ? 27 :
		(!active && (before & PAN_USB) ? 6 : 0);
	unsigned int i, word = f->values[0];

	assert(f->writes == change);
	for (i = 0; i < PAN_WORDS; i++)
		assert(!!(f->claimed & (1U << i)) == !!(d->users & pan_words[i].users));
	assert((word & 0x180) == (before & PAN_VIDEO ? 0x180U : 0U));
	if (active)
		assert((word & 0x4f) == 0x4f);
	if (d->users & PAN_VIDEO) {
		assert(pan_video_clock(d, 0) == (word & ~0x180U));
		assert(pan_video_clock(d, 1) == (word | 0x180U));
	}
	f->writes = 0;
}

int main(void)
{
	static const unsigned int orders[6][3] = {
		{ 1, 2, 4 }, { 1, 4, 2 }, { 2, 1, 4 },
		{ 2, 4, 1 }, { 4, 1, 2 }, { 4, 2, 1 }
	};
	struct fixture f = {0};
	struct pan_domain d = { .io = { &f, read_word, write_word }, .claim = claim, .drop = drop };
	unsigned int i, j, k, before;

	for (i = 0; i < PAN_WORDS; i++) {
		f.failure = i;
		assert(pan_join(&d, PAN_USB0) == -EBUSY);
		assert(!d.users && !f.claimed && !f.writes);
		if (i) {
			assert(!pan_join(&d, PAN_VIDEO));
			assert(pan_join(&d, PAN_USB1) == -EBUSY);
			assert(d.users == PAN_VIDEO && f.claimed == 1 && !f.writes);
			pan_leave(&d, PAN_VIDEO);
		}
	}
	for (i = 0; i < 6; i++) {
		for (j = 0; j < 6; j++) {
			f = (struct fixture){ .failure = PAN_WORDS, .values = { 0xfeed0000 } };
			for (k = 0; k < 3; k++) {
				before = d.users;
				assert(!pan_join(&d, orders[i][k]));
				assert(pan_join(&d, orders[i][k]) == -EBUSY);
				check(&d, before);
			}
			for (k = 0; k < 3; k++) {
				before = d.users;
				if (orders[j][k] == PAN_VIDEO) {
					pan_video_clock(&d, 0);
					f.writes = 0;
					before &= ~PAN_VIDEO;
				}
				pan_leave(&d, orders[j][k]);
				check(&d, before);
			}
			assert(!d.users && !f.claimed && (f.values[0] & 0xffff0000) == 0xfeed0000);
		}
	}
	puts("AVH shared USB/VPU controls PASS (36 lifecycle orders, 17 claim failures)");
	return 0;
}
