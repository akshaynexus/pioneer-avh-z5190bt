/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef GERDA_ISC_TABLE_H
#define GERDA_ISC_TABLE_H

/* 8.11 memblock_init +0x1844. The first link is a sentinel. A run of
 * multiple pages stores its count in the second and last prev fields.
 * The six u32 bitmaps are used, singleton, attached[2], pending[2].
 * Operate only on a private snapshot while holding control byte 9 bit 0.
 */
struct isc_page_link {
	u16 prev, next;
};

struct isc_table {
	struct isc_page_link *link;
	u32 *used, *single, *attached[2], *pending[2];
	u8 *heads;
	unsigned int pages, first;
};

static inline unsigned int isc_table_bytes(unsigned int pages)
{
	return 8 + 4 * pages + 6 * 4 * ((pages + 31) / 32);
}

static inline void isc_table_bind(struct isc_table *t, void *data, u8 *heads,
				  unsigned int pages, unsigned int first)
{
	unsigned int words = (pages + 31) / 32;

	t->pages = pages;
	t->first = first;
	t->heads = heads;
	t->link = (struct isc_page_link *)((u8 *)data + 8);
	t->used = (u32 *)(t->link + pages);
	t->single = t->used + words;
	t->attached[0] = t->single + words;
	t->attached[1] = t->attached[0] + words;
	t->pending[0] = t->attached[1] + words;
	t->pending[1] = t->pending[0] + words;
}

static inline bool isc_bit(const u32 *map, unsigned int page)
{
	return !!(map[page / 32] & (1U << (page % 32)));
}

static inline void isc_bit_set(u32 *map, unsigned int page, bool set)
{
	u32 mask = 1U << (page % 32);

	if (set)
		map[page / 32] |= mask;
	else
		map[page / 32] &= ~mask;
}

static inline unsigned int isc_span(const struct isc_table *t, unsigned int p)
{
	return isc_bit(t->single, p) ? 1 : t->link[p + 1].prev;
}

static inline bool isc_busy(const struct isc_table *t, unsigned int p)
{
	return isc_bit(t->attached[0], p) || isc_bit(t->attached[1], p) ||
	       isc_bit(t->pending[0], p) || isc_bit(t->pending[1], p);
}

/* Bits of [page, end) in the word containing page. Preserve unrelated
 * runs and the unused bits in the first and last bitmap words.
 */
static inline u32 isc_run_mask(unsigned int page, unsigned int end)
{
	unsigned int bits = end - (page & ~31U);
	u32 mask = ~0U << (page & 31);

	return bits >= 32 ? mask : mask & ((1U << bits) - 1);
}

/* Validate every run and the complete free list before following links
 * for mutation. Reject interior IDs, cycles, stale attach bits on free
 * pages and runs crossing the end of the reservation.
 */
static inline int isc_table_check(struct isc_table *t)
{
	unsigned int p, n, i, free_count = 0, prev = 0, last = 0;

	memset(t->heads, 0, t->pages);
	for (p = t->first; p < t->pages; p += n) {
		bool used = isc_bit(t->used, p);
		bool single = isc_bit(t->single, p);

		if (!single && p + 1 >= t->pages)
			return -EINVAL;
		n = isc_span(t, p);
		if (!single && (n < 2 || n > t->pages - p || t->link[p + n - 1].prev != n))
			return -EINVAL;
		for (i = p; i < p + n; i = (i | 31U) + 1) {
			unsigned int w = i / 32;
			u32 mask = isc_run_mask(i, p + n);

			if ((t->used[w] & mask) != (used ? mask : 0) ||
			    (t->single[w] & mask) != (single ? mask : 0))
				return -EINVAL;
			/* Only an allocated run's first page can be busy. */
			if (used && i == p)
				mask &= ~(1U << (p & 31));
			if ((t->attached[0][w] | t->attached[1][w] |
			     t->pending[0][w] | t->pending[1][w]) & mask)
				return -EINVAL;
		}
		t->heads[p] = 1;
		if (!used)
			free_count++;
	}
	for (p = t->link[0].next; p; p = t->link[p].next) {
		if (p >= t->pages || !t->heads[p] || isc_bit(t->used, p) ||
		    !free_count || t->link[p].prev != prev || isc_span(t, p) < last)
			return -EINVAL;
		free_count--;
		prev = p;
		last = isc_span(t, p);
	}
	return free_count || t->link[0].prev != prev ? -EINVAL : 0;
}

static inline void isc_unlink(struct isc_table *t, unsigned int p)
{
	struct isc_page_link node = t->link[p];

	t->link[node.prev].next = node.next;
	t->link[node.next].prev = node.prev;
	t->link[p] = (struct isc_page_link){ p, p };
}

/* memblock_add_free_block inserts before the first equal-sized run. */
static inline unsigned int isc_best_fit(const struct isc_table *t, unsigned int count)
{
	unsigned int p = t->link[0].next;

	while (p && isc_span(t, p) < count)
		p = t->link[p].next;
	return p;
}

static inline void isc_mark_run(struct isc_table *t, unsigned int p,
				unsigned int count, bool used)
{
	unsigned int i;

	if (count > 1) {
		t->link[p + 1].prev = count;
		t->link[p + count - 1].prev = count;
	}
	for (i = p; i < p + count; i = (i | 31U) + 1) {
		unsigned int w = i / 32;
		u32 mask = isc_run_mask(i, p + count);

		if (count == 1)
			t->single[w] |= mask;
		else
			t->single[w] &= ~mask;
		if (used)
			t->used[w] |= mask;
		else
			t->used[w] &= ~mask;
	}
	if (!used) {
		unsigned int next = isc_best_fit(t, count);
		unsigned int prev = t->link[next].prev;

		t->link[p] = (struct isc_page_link){ prev, next };
		t->link[prev].next = p;
		t->link[next].prev = p;
	}
}

static inline unsigned int isc_table_alloc(struct isc_table *t, unsigned int count)
{
	unsigned int p = isc_best_fit(t, count);
	unsigned int size;

	if (!p || !count)
		return 0;
	size = isc_span(t, p);
	isc_unlink(t, p);
	if (size > count) {
		isc_mark_run(t, p + count, size - count, false);
		t->heads[p + count] = 1;
	}
	isc_mark_run(t, p, count, true);
	return p;
}

static inline int isc_table_op(struct isc_table *t, unsigned int cmd,
			       unsigned int p, unsigned int count)
{
	unsigned int left, right;

	if (p >= t->pages || !t->heads[p] || !isc_bit(t->used, p) || isc_span(t, p) != count)
		return -EINVAL;
	switch (cmd) {
	case ISC_FREE:
		if (isc_busy(t, p))
			return -EBUSY;
		right = p + count;
		if (p > t->first && !isc_bit(t->used, p - 1)) {
			left = isc_bit(t->single, p - 1) ? 1 : t->link[p - 1].prev;
			t->heads[p] = 0;
			p -= left;
			count += left;
			isc_unlink(t, p);
		}
		if (right < t->pages && !isc_bit(t->used, right)) {
			count += isc_span(t, right);
			isc_unlink(t, right);
			t->heads[right] = 0;
		}
		isc_mark_run(t, p, count, false);
		return 0;
	case ISC_ATTACH:
	case ISC_DETACH:
		if (isc_bit(t->attached[1], p) != (cmd == ISC_DETACH) ||
		    isc_bit(t->pending[1], p))
			return cmd == ISC_ATTACH ? -EBUSY : -EINVAL;
		isc_bit_set(t->pending[1], p, true);
		return 0;
	case ISC_ATTACH_POST:
	case ISC_DETACH_POST:
		if (!isc_bit(t->pending[1], p))
			return -EINVAL;
		isc_bit_set(t->attached[1], p, cmd == ISC_ATTACH_POST);
		isc_bit_set(t->pending[1], p, false);
		return 0;
	default:
		return -ENOTTY;
	}
}

/* Publish a successful mutation while the peer lock is still held.
 * Only allocation and free change the run layout. For PRE and POST
 * only the affected CPU 1 bitmap words need to cross the shared bus.
 */
static inline void isc_table_publish(const struct isc_table *t, void *shared,
				     unsigned int cmd, unsigned int p)
{
	struct isc_table peer;
	unsigned int w = p / 32;

	isc_table_bind(&peer, shared, NULL, t->pages, t->first);
	if (cmd == ISC_ALLOC || cmd == ISC_FREE) {
		memcpy(peer.link, t->link, isc_table_bytes(t->pages) - 8);
		return;
	}
	if (cmd == ISC_ATTACH_POST || cmd == ISC_DETACH_POST)
		peer.attached[1][w] = t->attached[1][w];
	peer.pending[1][w] = t->pending[1][w];
}

#endif
