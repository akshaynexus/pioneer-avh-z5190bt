/* SPDX-License-Identifier: GPL-2.0-only */
/* Single-producer input to the receiver's libvpu.so.0 AVC decoder. */
#ifndef AVH_AVC_STREAM_H
#define AVH_AVC_STREAM_H

extern int VPU_DecGetBitstreamBuffer(void *, unsigned int *, unsigned int *,
				     unsigned int *);
extern int VPU_DecUpdateBitstreamBuffer(void *, unsigned int);
extern int vdi_write_memory(unsigned int, unsigned char *, const unsigned char *,
			    unsigned int, unsigned int);

struct avc_stream {
	void *decoder;
	unsigned char *user;
	unsigned int base, size;
};

enum avc_status { AVC_INVALID = -1, AVC_QUEUED, AVC_FULL };

/* VDI takes a mapped userspace pointer for the copy. The decoder uses
 * device addresses for its read and write cursors. Only copy into the
 * caller's live mapping, using the core-zero little-endian mode (0).
 * The caller must serialize updates for this instance.
 */
static inline enum avc_status avc_queue(const struct avc_stream *s,
				       const unsigned char *data, unsigned int len)
{
	unsigned int rd, wr, room, gap, first;

	if (!s || !s->decoder || !s->user || s->user == (void *)-1 || !data || !len ||
	    s->size < 3072 || s->size > 3 * 1024 * 1024 || (s->size & 1023) ||
	    !s->base || (s->base & 511) || s->base > ~0U - s->size ||
	    VPU_DecGetBitstreamBuffer(s->decoder, &rd, &wr, &room))
		return AVC_INVALID;
	rd -= s->base;
	wr -= s->base;
	if (rd >= s->size || wr >= s->size)
		return AVC_INVALID;
	/* 0x7776..0x77c4 reserves 2049 bytes and rounds down to sectors.
	 * Recheck the gap before trusting a count computed by subtraction.
	 */
	gap = rd > wr ? rd - wr : s->size - wr + rd;
	if (gap <= 2049 || len > room || len > ((gap - 2049) & ~511U))
		return AVC_FULL;
	first = s->size - wr;
	if (first > len)
		first = len;
	if (vdi_write_memory(0, s->user + wr, data, first, 0) != (int)first ||
	    (first < len && vdi_write_memory(0, s->user, data + first,
					      len - first, 0) != (int)(len - first)))
		return AVC_INVALID;
	/* Publish only after both parts of a wrapped write are visible. */
	__atomic_thread_fence(__ATOMIC_RELEASE);
	return VPU_DecUpdateBitstreamBuffer(s->decoder, len) ? AVC_INVALID : AVC_QUEUED;
}

#endif
