// SPDX-License-Identifier: GPL-2.0-only
/* Native replay. These are ordinary process arrays, including the sixth
 * synthetic SDMAC bank, which is absent from the physical backend.
 */
#include <assert.h>
#include <stdio.h>
#include "panasonic_sdmac.h"

struct transaction { unsigned int address, value; };
struct vector {
	unsigned int op, seed, channel, arg;
	int result;
	unsigned int count;
	struct transaction writes[21];
};
static const struct vector vectors[] = {
#include "board_vectors.h"
};
struct replay {
	unsigned int memory[PAN_BANKS + 1][1024];
	unsigned int pos;
	const struct vector *v;
};

static unsigned int read_bank(void *ctx, enum pan_bank bank, unsigned int reg)
{
	struct replay *b = ctx;

	assert(bank <= PAN_BANKS && reg < 4096 && !(reg & 3));
	return b->memory[bank][reg / 4];
}

static void write_bank(void *ctx, enum pan_bank bank, unsigned int reg, unsigned int val)
{
	struct replay *b = ctx;
	const struct transaction *t;

	assert(bank <= PAN_BANKS && reg < 4096 && !(reg & 3));
	assert(b->pos < b->v->count);
	t = &b->v->writes[b->pos++];
	assert(t->address == bank * 4096u + reg && t->value == val);
	b->memory[bank][reg / 4] = val;
}

static int run(struct replay *b)
{
	const struct vector *v = b->v;
	const struct pan_io io = { b, read_bank, write_bank };
	const struct pan_sdma s = { &io, v->channel, 4 };
	unsigned int *channel = &b->memory[PAN_BANKS][sdma_reg(&s, 0) / 4];

	channel[0x10 / 4] = v->arg == 1 ? 16 : 0;
	switch (v->op) {
	case 0: pan_deactivate(&io); break;
	case 1: pan_activate(&io); break;
	case 2: case 3: pan_link(&io, v->op == 3); break;
	case 4: return pan_sdma_init(&s);
	case 5: return pan_sdma_kick(&s, 0x261000, v->arg, v->arg == 512);
	case 6: return pan_sdma_cancel(&s);
	case 7:
		channel[0x1c / 4] = v->arg & 0xffff;
		return pan_sdma_irq(&s, v->arg >> 16);
	case 8:
		channel[0x10 / 4] = (v->arg & 0x10) ? 16 : 0;
		return (int)pan_sdma_stop(&s, v->arg);
	default: assert(0);
	}
	return 0;
}

int main(void)
{
	struct replay bus;
	unsigned int i, bank, j, stores = 0;

	for (i = 0; i < sizeof(vectors) / sizeof(*vectors); i++) {
		bus.v = &vectors[i];
		bus.pos = 0;
		for (bank = 0; bank <= PAN_BANKS; bank++)
			for (j = 0; j < 1024; j++)
				bus.memory[bank][j] = bus.v->seed;
		assert(run(&bus) == bus.v->result);
		assert(bus.pos == bus.v->count);
		stores += bus.pos;
	}
	printf("AVH-UDC board, pull-up and SDMAC register replay PASS (%u cases, %u writes)\n",
	       i, stores);
	return 0;
}
