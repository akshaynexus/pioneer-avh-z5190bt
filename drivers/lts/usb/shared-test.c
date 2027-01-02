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
	unsigned int orders[24][4], n = 0;
	struct fixture f = {0};
	struct pan_domain d = { .io = { &f, read_word, write_word }, .claim = claim, .drop = drop };
	unsigned int i, j, k, before, failures = 0;

	/* Every order of the two device ports, the VPU and the host pair. */
	for (i = 0; i < 256; i++) {
		unsigned int a = i & 3, b = i >> 2 & 3, c = i >> 4 & 3, e = i >> 6;

		if ((1U << a | 1U << b | 1U << c | 1U << e) != 15)
			continue;
		orders[n][0] = 1U << a;
		orders[n][1] = 1U << b;
		orders[n][2] = 1U << c;
		orders[n++][3] = 1U << e;
	}
	assert(n == 24);
	assert(pan_join(&d, PAN_USB) == -EBUSY && pan_join(&d, 16) == -EBUSY);
	for (i = 0; i < PAN_WORDS; i++) {
		f.failure = i;
		assert(pan_join(&d, PAN_USB0) == -EBUSY);
		failures++;
		assert(!d.users && !f.claimed && !f.writes);
		if (pan_words[i].users & PAN_HOST) {
			assert(pan_join(&d, PAN_HOST) == -EBUSY);
			failures++;
			assert(!d.users && !f.claimed && !f.writes);
		}
		if (i) {
			assert(!pan_join(&d, PAN_VIDEO));
			assert(pan_join(&d, PAN_USB1) == -EBUSY);
			failures++;
			assert(d.users == PAN_VIDEO && f.claimed == 1 && !f.writes);
			pan_leave(&d, PAN_VIDEO);
		}
	}
	for (i = 0; i < n; i++) {
		for (j = 0; j < n; j++) {
			f = (struct fixture){ .failure = PAN_WORDS, .values = { 0xfeed0000 } };
			for (k = 0; k < 4; k++) {
				before = d.users;
				assert(!pan_join(&d, orders[i][k]));
				assert(pan_join(&d, orders[i][k]) == -EBUSY);
				check(&d, before);
			}
			for (k = 0; k < 4; k++) {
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
	printf("AVH shared USB/VPU controls PASS (576 lifecycle orders, %u claim failures)\n", failures);
	return 0;
}
