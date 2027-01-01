/* SPDX-License-Identifier: GPL-2.0-only */
/* Single-producer input to the receiver's libvpu.so.0 AVC decoder. */
#ifndef AVH_AVC_STREAM_H
#define AVH_AVC_STREAM_H

extern int VPU_DecGetBitstreamBuffer(void *, unsigned int *, unsigned int *,
				     unsigned int *);
extern int VPU_DecUpdateBitstreamBuffer(void *, unsigned int);
extern int VPU_DecSetRdPtr(void *, unsigned int, int);
extern void *GetPendingInst(unsigned int);
extern int vdi_write_memory(unsigned int, unsigned char *, const unsigned char *,
			    unsigned int, unsigned int);

struct avc_stream {
	void *decoder;
	unsigned char *user;
	unsigned int base, size;
	int draining;
};

enum avc_status { AVC_INVALID = -1, AVC_QUEUED, AVC_FULL, AVC_ENDED, AVC_BUSY };

static inline int avc_valid(const struct avc_stream *s)
{
	return s && s->decoder && s->user && s->user != (void *)-1 &&
		s->size >= 3072 && s->size <= 3 * 1024 * 1024 && !(s->size & 1023) &&
		s->base && !(s->base & 511) && s->base <= ~0U - s->size;
}

/* VDI takes a mapped userspace pointer for the copy. The decoder uses
 * device addresses for its read and write cursors. Only copy into the
 * caller's live mapping, using the core-zero little-endian mode (0).
 * The caller must serialize updates for this instance.
 */
static inline enum avc_status avc_queue(const struct avc_stream *s,
				       const unsigned char *data, unsigned int len)
{
	unsigned int rd, wr, room, gap, first;

	if (!avc_valid(s) || !data || !len)
		return AVC_INVALID;
	if (s->draining)
		return AVC_ENDED;
	if (VPU_DecGetBitstreamBuffer(s->decoder, &rd, &wr, &room))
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

/* A zero-length VDI update marks EOS. It does not advance either cursor.
 * Completion and draining of delayed pictures belong to the caller.
 */
static inline enum avc_status avc_end(struct avc_stream *s)
{
	if (!avc_valid(s))
		return AVC_INVALID;
	if (s->draining)
		return AVC_ENDED;
	if (VPU_DecUpdateBitstreamBuffer(s->decoder, 0))
		return AVC_INVALID;
	s->draining = 1;
	return AVC_QUEUED;
}

/* 8.11 acquires a non-recursive mutex to clear EOS and can modify a
 * cursor before reporting that a picture is pending. Check both first.
 * Keep publication stopped on any failed reset or mismatched readback.
 */
static inline enum avc_status avc_restart(struct avc_stream *s, unsigned int offset)
{
	unsigned int rd, wr, room;

	if (!avc_valid(s) || !s->draining || offset >= s->size)
		return AVC_INVALID;
	if (GetPendingInst(0))
		return AVC_BUSY;
	if (VPU_DecUpdateBitstreamBuffer(s->decoder, ~0U) ||
	    VPU_DecSetRdPtr(s->decoder, s->base + offset, 1) ||
	    VPU_DecGetBitstreamBuffer(s->decoder, &rd, &wr, &room) ||
	    rd != s->base + offset || wr != rd || !room)
		return AVC_INVALID;
	s->draining = 0;
	return AVC_QUEUED;
}

#endif
