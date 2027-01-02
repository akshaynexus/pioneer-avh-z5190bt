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

/* The VM keeps run heads across operations. Verify them independently
 * against a full physical-style scan without repairing the live index.
 */
static void check_heads(const struct isc_table *table)
{
	u8 rebuilt[4097];
	struct isc_table copy = *table;

	assert(table->pages <= sizeof(rebuilt));
	copy.heads = rebuilt;
	assert(!isc_table_check(&copy));
	assert(!memcmp(rebuilt, table->heads, table->pages));
}

static void check_fragmentation(void)
{
	enum { PAGES = 4097, SLOTS = 128, FIRST = 5 };
	u32 state = 0x1f436a25, page[SLOTS] = {0}, count[SLOTS] = {0};
	void *buf = calloc(1, isc_table_bytes(PAGES));
	u8 heads[PAGES];
	struct isc_table t;

	assert(buf);
	isc_table_bind(&t, buf, heads, PAGES, FIRST);
	isc_mark_run(&t, FIRST, PAGES - FIRST, false);
	assert(!isc_table_check(&t));
	for (unsigned int i = 0; i < 8192; i++) {
		state = state * 1664525U + 1013904223U;
		unsigned int slot = state >> 25;

		if (page[slot]) {
			assert(!isc_table_op(&t, ISC_FREE, page[slot], count[slot]));
			page[slot] = 0;
		} else {
			unsigned int n = 1 + (state >> 8) % 128;
			unsigned int p = isc_table_alloc(&t, n);

			if (p) {
				page[slot] = p;
				count[slot] = n;
				assert(!isc_table_op(&t, ISC_ATTACH, p, n));
				assert(!isc_table_op(&t, ISC_ATTACH_POST, p, n));
				assert(isc_table_op(&t, ISC_FREE, p, n) == -EBUSY);
				assert(!isc_table_op(&t, ISC_DETACH, p, n));
				assert(!isc_table_op(&t, ISC_DETACH_POST, p, n));
			}
		}
		check_heads(&t);
	}
	for (unsigned int i = 0; i < SLOTS; i++)
		if (page[i])
			assert(!isc_table_op(&t, ISC_FREE, page[i], count[i]));
	check_heads(&t);
	assert(isc_table_alloc(&t, PAGES - FIRST) == FIRST);
	check_heads(&t);
	free(buf);
}

/* Check all first/last bit positions, including runs with a full middle
 * word. Poison padding on both sides and flip each live bit in isolation.
 */
static void check_run(unsigned int first, unsigned int count, bool used)
{
	unsigned int end = first + count, bits = (end + 31U) & ~31U;
	u32 buf[128] = {0};
	u8 heads[96];
	struct isc_table t;

	assert(end <= sizeof(heads) && isc_table_bytes(end) <= sizeof(buf));
	isc_table_bind(&t, buf, heads, end, first);
	u32 *maps[] = { t.used, t.single, t.attached[0], t.attached[1],
			t.pending[0], t.pending[1] };
	for (unsigned int i = 0; i < bits; i++) {
		bool padding = i < first || i >= end;

		isc_bit_set(t.used, i, padding || !used);
		isc_bit_set(t.single, i, padding || count != 1);
		for (unsigned int j = 2; j < 6; j++)
			isc_bit_set(maps[j], i, padding);
	}
	isc_mark_run(&t, first, count, used);
	assert(!isc_table_check(&t));
	for (unsigned int i = 0; i < bits; i++) {
		bool padding = i < first || i >= end;

		assert(isc_bit(t.used, i) == (padding || used));
		assert(isc_bit(t.single, i) == (padding || count == 1));
		if (padding)
			continue;
		for (unsigned int j = 0; j < 6; j++) {
			bool bit = isc_bit(maps[j], i);
			bool allowed = j >= 2 && used && i == first;

			isc_bit_set(maps[j], i, !bit);
			assert(isc_table_check(&t) == (allowed ? 0 : -EINVAL));
			isc_bit_set(maps[j], i, bit);
		}
	}
}

/* Distinct contents expose accidental copies of the metadata header, CPU 0
 * flags, adjacent bitmap words or free list during an attachment operation.
 */
static void check_publish(void)
{
	enum { PAGES = 33, BITMAPS = 2 + PAGES, WORDS = BITMAPS + 6 * 2 };
	u32 src[WORDS], dst[WORDS], expected[WORDS];
	struct isc_table t;

	memset(src, 0xff, sizeof(src));
	isc_table_bind(&t, src, NULL, PAGES, 1);
	for (unsigned int p = 31; p <= 32; p++) {
		for (unsigned int cmd = ISC_ATTACH; cmd <= ISC_DETACH_POST; cmd++) {
			memset(dst, 0, sizeof(dst));
			memset(expected, 0, sizeof(expected));
			expected[BITMAPS + 5 * 2 + p / 32] = ~0U;
			if (cmd == ISC_ATTACH_POST || cmd == ISC_DETACH_POST)
				expected[BITMAPS + 3 * 2 + p / 32] = ~0U;
			isc_table_publish(&t, dst, cmd, p);
			assert(!memcmp(dst, expected, sizeof(dst)));
		}
	}
}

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

/* Verify table.h directly against CPU 0's raw 0x20101f0c initialized 6 MiB
 * pool metadata (1536 pages, first=2) and subsequent stock iscdrv.ko steps.
 */
static unsigned int check_boot_pool(const char *path)
{
	enum { PAGES = 1536, FIRST = 2 };
	unsigned int bytes = isc_table_bytes(PAGES), steps = 0;
	u32 buf[2048], published[2048], expected[2048], op[4];
	u8 heads[PAGES];
	struct isc_table table, peer;
	FILE *f = fopen(path, "rb");

	assert(f && bytes <= sizeof(buf));
	assert(fread(buf, bytes, 1, f) == 1);
	isc_table_bind(&table, buf, heads, PAGES, FIRST);
	/* Validate CPU 0's raw initial bytes without calling isc_mark_run(). */
	assert(!isc_table_check(&table));
	memcpy(published, buf, bytes);
	isc_table_bind(&peer, published, NULL, PAGES, FIRST);
	while (fread(op, sizeof(op), 1, f)) {
		unsigned int cmd = op[0], p = op[1], pages = op[2];
		int rc = 0;

		assert(fread(expected, bytes, 1, f) == 1);
		if (cmd == ISC_ALLOC) {
			assert(isc_table_alloc(&table, pages) == p);
			if (!p)
				rc = -ENOMEM;
		} else if (cmd <= ISC_DETACH_POST) {
			rc = isc_table_op(&table, cmd, p, pages);
		} else {
			assert(cmd == 7 || cmd == 8);
			isc_bit_set(cmd == 7 ? table.attached[0] : table.pending[0], p, pages);
			isc_bit_set(cmd == 7 ? peer.attached[0] : peer.pending[0], p, pages);
		}
		if (!rc && cmd <= ISC_DETACH_POST)
			isc_table_publish(&table, published, cmd, p);
		assert(rc == (int)op[3]);
		assert(!memcmp(buf, expected, bytes));
		assert(!memcmp(published, expected, bytes));
		check_heads(&table);
		steps++;
	}
	assert(feof(f) && !ferror(f) && steps == 20);
	fclose(f);
	return steps;
}

int main(int argc, char **argv)
{
	struct isc_table table, peer;
	u32 buf[1024] = { 12 | (256U << 16) }, expected[1024], op[4];
	u32 published[1024];
	u8 heads[256];
	unsigned int steps = 0, boot_steps = 0;
	FILE *f;

	assert(argc == 2 || argc == 3);
	f = fopen(argv[1], "rb");
	assert(f);
	isc_table_bind(&table, buf, heads, 256, 1);
	isc_mark_run(&table, 1, 255, false);
	assert(!isc_table_check(&table));
	memcpy(published, buf, sizeof(buf));
	isc_table_bind(&peer, published, NULL, 256, 1);
	while (fread(op, sizeof(op), 1, f)) {
		unsigned int cmd = op[0], p = op[1], pages = op[2];
		int rc = 0;

		assert(fread(expected, isc_table_bytes(256), 1, f) == 1);
		if (cmd == ISC_ALLOC) {
			assert(isc_table_alloc(&table, pages) == p);
			if (!p)
				rc = -ENOMEM;
		} else if (cmd <= ISC_DETACH_POST) {
			rc = isc_table_op(&table, cmd, p, pages);
		} else {
			assert(cmd == 7 || cmd == 8);
			isc_bit_set(cmd == 7 ? table.attached[0] : table.pending[0], p, pages);
			isc_bit_set(cmd == 7 ? peer.attached[0] : peer.pending[0], p, pages);
		}
		if (!rc && cmd <= ISC_DETACH_POST)
			isc_table_publish(&table, published, cmd, p);
		assert(rc == (int)op[3]);
		assert(!memcmp(buf, expected, isc_table_bytes(256)));
		assert(!memcmp(published, expected, isc_table_bytes(256)));
		check_heads(&table);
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
	check_fragmentation();
	check_publish();
	for (unsigned int first = 1; first <= 32; first++)
		for (unsigned int n = 1; n <= 64; n++) {
			check_run(first, n, false);
			check_run(first, n, true);
		}
	if (argc == 3)
		boot_steps = check_boot_pool(argv[2]);
	printf("AVH-ISC-TABLE-PASS (%u stock transitions, %u CPU0 boot-pool transitions)\n",
	       steps, boot_steps);
}
