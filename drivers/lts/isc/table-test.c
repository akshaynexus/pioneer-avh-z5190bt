// SPDX-License-Identifier: GPL-2.0-only
// Host-only. Compare every metadata word, including untouched peer bits.
#include <assert.h>
#include <errno.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef uint8_t u8;
typedef uint16_t u16;
typedef uint32_t u32;
enum { ISC_ALLOC = 1, ISC_FREE, ISC_ATTACH, ISC_DETACH, ISC_ATTACH_POST, ISC_DETACH_POST };
#include "table.h"

/* Exercise the port guard independently of the 256-page stock trace.
 * The last page occupies a new bitmap word. Prefix pages are never data.
 */
static void check_prefix(void)
{
	const unsigned int pages = 4097, first = 5;
	void *buf = calloc(1, isc_table_bytes(pages));
	u8 *heads = malloc(pages);
	struct isc_table t;

	assert(buf && heads);
	isc_table_bind(&t, buf, heads, pages, first);
	isc_mark_run(&t, first, pages - first, false);
	assert(!isc_table_check(&t));
	assert(isc_table_alloc(&t, pages - first - 1) == first);
	assert(!isc_table_check(&t));
	assert(isc_table_alloc(&t, 1) == pages - 1);
	assert(!isc_table_check(&t));
	assert(!isc_table_alloc(&t, 1));
	assert(isc_table_op(&t, ISC_ATTACH, first - 1, 1) == -EINVAL);
	assert(isc_table_op(&t, ISC_ATTACH, first + 1, pages - first - 2) == -EINVAL);
	assert(!isc_table_op(&t, ISC_ATTACH, pages - 1, 1));
	assert(isc_table_op(&t, ISC_FREE, pages - 1, 1) == -EBUSY);
	assert(!isc_table_op(&t, ISC_DETACH_POST, pages - 1, 1));
	assert(!isc_table_op(&t, ISC_FREE, first, pages - first - 1));
	assert(!isc_table_check(&t));
	assert(!isc_table_op(&t, ISC_FREE, pages - 1, 1));
	assert(!isc_table_check(&t));
	assert(isc_table_alloc(&t, pages - first) == first);
	assert(!isc_table_check(&t));
	free(buf);
	free(heads);
}

int main(int argc, char **argv)
{
	struct isc_table table;
	u32 buf[1024] = { 12 | (256U << 16) }, expected[1024], op[4];
	u8 heads[256];
	unsigned int steps = 0;
	FILE *f;

	assert(argc == 2);
	f = fopen(argv[1], "rb");
	assert(f);
	isc_table_bind(&table, buf, heads, 256, 1);
	isc_mark_run(&table, 1, 255, false);
	while (fread(op, sizeof(op), 1, f)) {
		unsigned int cmd = op[0], p = op[1], pages = op[2];
		int rc = 0;

		assert(fread(expected, isc_table_bytes(256), 1, f) == 1);
		assert(!isc_table_check(&table));
		if (cmd == ISC_ALLOC) {
			assert(isc_table_alloc(&table, pages) == p);
			if (!p)
				rc = -ENOMEM;
		} else if (cmd <= ISC_DETACH_POST) {
			rc = isc_table_op(&table, cmd, p, pages);
		} else {
			assert(cmd == 7 || cmd == 8);
			isc_bit_set(cmd == 7 ? table.attached[0] : table.pending[0], p, pages);
		}
		assert(rc == (int)op[3]);
		assert(!memcmp(buf, expected, isc_table_bytes(256)));
		steps++;
	}
	assert(feof(f) && !ferror(f) && steps == 241);
	fclose(f);
	assert(!isc_table_check(&table));
	assert(isc_table_op(&table, ISC_FREE, 256, 1) == -EINVAL);
	assert(isc_table_op(&table, ISC_ATTACH, 2, 1) == -EINVAL);
	table.link[1].next = 1;
	assert(isc_table_check(&table) == -EINVAL);
	table.link[1].next = 256;
	assert(isc_table_check(&table) == -EINVAL);
	table.link[1].next = 0;
	table.link[2].prev = 256;
	assert(isc_table_check(&table) == -EINVAL);
	table.link[2].prev = 255;
	assert(!isc_table_check(&table));
	isc_bit_set(table.pending[0], 255, true);
	assert(isc_table_check(&table) == -EINVAL);
	check_prefix();
	printf("AVH-ISC-TABLE-PASS (%u stock transitions)\n", steps);
}
