// SPDX-License-Identifier: GPL-2.0-only
// VM-only control and data-path checks for the pinned receiver libvpu.
#include "vpu-test.h"
#include "avc-stream.h"
#include "avc-sample.h"
#include "avc-moving.h"
#include "software-check.h"

enum {
	RUN = 0x00, DOWNLOAD = 0x04, PC = 0x18,
	CODE = 0x100, WORK = 0x104, PARAM = 0x108, RD = 0x120, WR = 0x124,
	BUSY = 0x160, COMMAND = 0x164, SEQ_INIT = 1, SEQ_END = 2,
	PICTURE = 3, SET_FRAME = 4, CLEAR_EOS = 6, FLUSH = 8,
	STREAM_PARAM = 0x114, EOS_BIT = 4, PACKET = 1024, PICTURES = 120,
	CODE_BYTES = 0x3e000, WORK_BYTES = 0x22e900, PARAM_BYTES = 0x2800,
	PS_BYTES = 0x80000, SLICE_BYTES = 0x17e800, RING_BYTES = 16384,
	BIT_WORDS = 0x17000,
};

/* The decoder library exports this 96-byte structure. Its normal OMX
 * caller fills references to a much larger physical workspace. Supply only
 * the slots needed here, using VM tokens and process-local mappings.
 */
struct workspace {
	u32 reserved[3], code, work, param, stream, ps, mv, slice;
	u32 unused[7], user_bias, rest[6];
};
struct dec_open {
	u32 format, start, bytes, options[17];
};
struct frame {
	u32 y, cb, cr, options[9];
};
_Static_assert(sizeof(struct workspace) == 96, "8.11 VpuDecInfo");
_Static_assert(sizeof(struct dec_open) == 80, "8.11 DecOpenParam");
_Static_assert(sizeof(struct frame) == 48, "8.11 FrameBuffer");

extern struct workspace _G_VpuDecInfo;
extern const u16 bit_code[BIT_WORDS];
extern int vdi_attach_dma_memory(u32, struct buffer *);
extern int VPU_Init(u32), VPU_DeInit(u32), VPU_IsInit(u32), VPU_IsBusy(u32);
extern int VPU_GetOpenInstanceNum(u32);
extern int VPU_DecOpen(void **, struct dec_open *), VPU_DecClose(void *);
extern int VPU_DecIssueSeqInit(void *), VPU_DecCompleteSeqInit(void *, u32 *);
extern int VPU_DecRegisterFrameBuffer(void *, struct frame *, u32, u32, u32, u32);
extern int VPU_DecGetFrameBuffer(void *, u32, struct frame *);
extern int VPU_DecStartOneFrame(void *, u32 *), VPU_DecGetOutputInfo(void *, u32 *);
extern int VPU_DecBitBufferFlush(void *);
extern void *memcpy(void *, const void *, u32), *memset(void *, int, u32);
extern int mprotect(void *, u32, int), memcmp(const void *, const void *, u32);
extern u32 alarm(u32);
static unsigned char captured[PICTURES][PACKET];

/* These synchronous calls wait inside libvpu. A separate process
 * acknowledges the commands in shared RAM. It never runs the codec.
 */
static void acknowledge(u32 reg, u32 expected)
{
	while (vdi_read_register(0, reg) != expected)
		usleep(1000);
	CHECK(vdi_read_register(0, BUSY) == 1);
	if (reg == RUN)
		vdi_write_register(0, PC, 1);
	vdi_write_register(0, BUSY, 0);
}

static int start_peer(void)
{
	int child = fork();

	CHECK(child >= 0);
	if (!child) {
		alarm(15);
		acknowledge(RUN, 1);
		acknowledge(COMMAND, SET_FRAME);
		acknowledge(COMMAND, FLUSH);
		for (u32 epoch = 0; epoch < 2; epoch++) {
			acknowledge(COMMAND, CLEAR_EOS);
			acknowledge(COMMAND, FLUSH);
		}
		acknowledge(COMMAND, SEQ_END);
		_exit(0);
	}
	return child;
}

static void complete(u32 command)
{
	CHECK(vdi_read_register(0, BUSY) == 1 && vdi_read_register(0, COMMAND) == command);
	vdi_write_register(0, BUSY, 0);
	vdi_write_register(0, STATUS, 1);
	vdi_write_register(0, REASON, 1U << command);
	trigger();
	CHECK(VPU_WaitInterrupt(0, 100) == (int)(1U << command));
	VPU_ClearInterrupt(0);
	vdi_write_register(0, STATUS, 0);
}

static void check_sequence(struct avc_stream *s, u32 ps)
{
	static unsigned char data[RING_BYTES];
	u32 info[0xfc / 4] = {0}, rd, wr, room;
	const u32 usable = RING_BYTES - 2560, tail = 8;
	void *h = s->decoder;

	CHECK(VPU_DecIssueSeqInit(h) == 11); /* empty stream */
	CHECK(!VPU_DecGetBitstreamBuffer(h, &rd, &wr, &room));
	CHECK(rd == s->base && wr == rd && room == usable);
	for (u32 i = 0; i < sizeof(data); i++)
		data[i] = (unsigned char)(13 * i + (i >> 8) + 1);
	CHECK(avc_queue(s, data, 0) == AVC_INVALID);
	CHECK(avc_queue(s, data, usable + 1) == AVC_FULL && !s->user[0]);
	CHECK(avc_queue(s, data, usable) == AVC_QUEUED);
	CHECK(!memcmp(s->user, data, usable) && avc_queue(s, data, 1) == AVC_FULL);
	CHECK(!VPU_DecIssueSeqInit(h));
	CHECK(vdi_read_register(0, 0x180) == s->base && vdi_read_register(0, 0x184) == 16);
	CHECK(vdi_read_register(0, 0x194) == ps && vdi_read_register(0, 0x198) == 512);
	CHECK(vdi_read_register(0, RD) == s->base && vdi_read_register(0, WR) == s->base + usable);

	/* While a command is pending, libvpu reads the hardware cursor and
	 * immediately publishes a successful write to the register bank.
	 */
	vdi_write_register(0, RD, s->base + RING_BYTES);
	CHECK(avc_queue(s, data, 1) == AVC_INVALID && vdi_read_register(0, WR) == s->base + usable);
	vdi_write_register(0, RD, s->base + usable);
	CHECK(avc_queue(s, data, RING_BYTES - usable - tail) == AVC_QUEUED);
	CHECK(vdi_read_register(0, WR) == s->base + RING_BYTES - tail);
	/* Reject the synthetic data and check that the lock is released. */
	vdi_write_register(0, RD, s->base + RING_BYTES - tail);
	vdi_write_register(0, 0x1c0, 0);
	vdi_write_register(0, 0x1e0, 0x1234);
	complete(SEQ_INIT);
	CHECK(VPU_DecCompleteSeqInit(h, info) == 1 && info[0x98 / 4] == 0x1234);
	CHECK(!VPU_DecGetBitstreamBuffer(h, &rd, &wr, &room));
	CHECK(rd == s->base + RING_BYTES - tail && wr == rd && room == usable);
	CHECK(avc_queue(s, annex_b, sizeof(annex_b)) == AVC_QUEUED);
	CHECK(!memcmp(s->user + RING_BYTES - tail, annex_b, tail));
	CHECK(!memcmp(s->user, annex_b + tail, sizeof(annex_b) - tail));
	CHECK(!VPU_DecIssueSeqInit(h));
	CHECK(vdi_read_register(0, WR) == s->base + sizeof(annex_b) - tail);

	/* Synthetic 64 x 64 metadata requests two frame descriptors. */
	vdi_write_register(0, 0x1c0, 1);
	vdi_write_register(0, 0x1c4, (64U << 16) | 64U);
	vdi_write_register(0, 0x1cc, 2);
	vdi_write_register(0, 0x1e0, 0);
	vdi_write_register(0, 0x1e4, 1);
	vdi_write_register(0, 0x1e8, 30);
	complete(SEQ_INIT);
	CHECK(!VPU_DecCompleteSeqInit(h, info));
	CHECK(info[0] == 64 && info[1] == 64 && info[12] == 2);
}

static void no_picture(void *h)
{
	u32 output[0x2a8 / 4] = {0};

	/* Explicit no-picture response. Never report a decoded frame. */
	vdi_write_register(0, 0x1d8, 0);
	vdi_write_register(0, 0x1dc, ~0U);
	vdi_write_register(0, 0x1c4, ~0U);
	complete(PICTURE);
	CHECK(!VPU_DecGetOutputInfo(h, output));
	CHECK(output[0] == ~0U && output[1] == ~0U && !output[8]);
	CHECK(!GetPendingInst(0) && VPU_DecGetOutputInfo(h, output) == 11);
}

static void check_picture(void *h, u32 base, u32 slice)
{
	struct frame frames[2] = {0}, received;
	u32 picture[32] = {0};

	for (u32 i = 0; i < 2; i++) {
		frames[i].y = base + 8192 * i;
		frames[i].cb = frames[i].y + 4096;
		frames[i].cr = frames[i].cb + 1024;
	}
	CHECK(VPU_DecRegisterFrameBuffer(h, frames, 1, 64, 64, 0) == 9);
	CHECK(VPU_DecRegisterFrameBuffer(h, frames, 2, 63, 64, 0) == 10);
	CHECK(!VPU_DecRegisterFrameBuffer(h, frames, 2, 64, 64, 0));
	CHECK(vdi_read_register(0, 0x180) == 2 && vdi_read_register(0, 0x188) == slice);
	CHECK(vdi_read_register(0, 0x18c) == SLICE_BYTES / 1024);
	CHECK(!VPU_DecGetFrameBuffer(h, 1, &received));
	CHECK(!memcmp(&received, &frames[1], sizeof(received)));
	CHECK(!VPU_DecStartOneFrame(h, picture));
	no_picture(h);
}

static void check_stream(struct avc_stream *s)
{
	unsigned char packet[PACKET];
	u32 picture[32] = {0}, rd, wr, room, cursor = 0, splits = 0, exact = 0;
	void *h = s->decoder;

	CHECK(!VPU_DecBitBufferFlush(h));
	CHECK(vdi_read_register(0, RD) == s->base && vdi_read_register(0, WR) == s->base);
	for (u32 i = 0; i < PICTURES; i++) {
		const u32 n = i % 6, len = starts[n + 1] - starts[n];
		u32 first = RING_BYTES - cursor;
		int last = i % 60 == 59;

		/* Complete each AU with an Annex B filler-data NAL. The 1024-byte
		 * transfer forces repeated exact and split wraps in the live ring.
		 */
		CHECK(starts[n + 1] <= sizeof(moving) && len <= PACKET - 6);
		memcpy(packet, moving + starts[n], len);
		memcpy(packet + len, "\0\0\0\1\014", 5);
		memset(packet + len + 5, 0xff, PACKET - len - 6);
		packet[PACKET - 1] = 0x80;
		CHECK(avc_queue(s, packet, PACKET) == AVC_QUEUED);
		CHECK(!VPU_DecStartOneFrame(h, picture) && GetPendingInst(0) == h);
		CHECK(vdi_read_register(0, RD) == s->base + cursor);
		if (first < PACKET)
			splits++;
		else if (first == PACKET)
			exact++;
		if (first > PACKET)
			first = PACKET;
		memcpy(captured[i], s->user + cursor, first);
		if (first < PACKET)
			memcpy(captured[i] + first, s->user, PACKET - first);
		CHECK(!memcmp(packet, captured[i], PACKET));
		cursor = (cursor + PACKET) % RING_BYTES;
		CHECK(vdi_read_register(0, WR) == s->base + cursor);
		CHECK(!(vdi_read_register(0, STREAM_PARAM) & EOS_BIT));
		if (last) {
			CHECK(avc_end(s) == AVC_QUEUED && avc_end(s) == AVC_ENDED);
			CHECK(vdi_read_register(0, STREAM_PARAM) & EOS_BIT);
			CHECK(avc_queue(s, packet, PACKET) == AVC_ENDED);
			CHECK(avc_restart(s, 0) == AVC_BUSY);
			CHECK(vdi_read_register(0, WR) == s->base + cursor);
		}
		if (!i)
			CHECK(VPU_WaitInterrupt(0, 1) == -1 && GetPendingInst(0) == h);
		vdi_write_register(0, RD, s->base + cursor);
		no_picture(h);
		CHECK(!VPU_DecGetBitstreamBuffer(h, &rd, &wr, &room));
		CHECK(rd == s->base + cursor && wr == rd && room == RING_BYTES - 2560);
		if (last) {
			cursor = i + 1 == PICTURES ? 0 : RING_BYTES - 64;
			CHECK(avc_restart(s, RING_BYTES) == AVC_INVALID);
			CHECK(avc_restart(s, cursor) == AVC_QUEUED);
			CHECK(!(vdi_read_register(0, STREAM_PARAM) & EOS_BIT));
			CHECK(!GetPendingInst(0) && vdi_read_register(0, WR) == s->base + cursor);
		}
	}
	CHECK(exact == 3 && splits == 4 && !VPU_IsBusy(0));
	CHECK(VPU_WaitInterrupt(0, 0) == -1);
}

void check_decoder(void)
{
	struct workspace *w = &_G_VpuDecInfo;
	struct buffer common, ps = { .size = PS_BYTES }, ring = { .size = RING_BYTES };
	struct buffer mv = { .size = 16384 }, frames = { .size = 16384 };
	struct buffer slice = { .size = SLICE_BYTES, .offset = 0x1000000 };
	struct dec_open args = { .bytes = RING_BYTES }; /* format zero is AVC */
	struct avc_stream stream = { .size = RING_BYTES };
	int child, status;

	CHECK(!vdi_init(0) && !vdi_get_common_memory(0, &common));
	CHECK(common.user && common.size == CODE_BYTES + WORK_BYTES + PARAM_BYTES);
	CHECK(!vdi_allocate_dma_memory(0, &ps) && !vdi_allocate_dma_memory(0, &ring));
	w->code = common.offset;
	w->work = w->code + CODE_BYTES;
	w->param = w->work + WORK_BYTES;
	w->user_bias = (u32)common.user - w->code;
	w->stream = ring.offset;
	w->ps = ps.offset;
	CHECK(!VPU_IsInit(0));
	child = start_peer();
	CHECK(!VPU_Init(0) && VPU_IsInit(0) == 1 && !VPU_IsBusy(0));
	CHECK(vdi_read_register(0, CODE) == w->code && vdi_read_register(0, WORK) == w->work);
	CHECK(vdi_read_register(0, PARAM) == w->param);
	CHECK(vdi_read_register(0, DOWNLOAD) == ((2047U << 16) | bit_code[2047]));
	for (u32 i = 0; i < BIT_WORDS; i++)
		CHECK(((u16 *)common.user)[i ^ 3] == bit_code[i]);
	check_staged();
	CHECK(VPU_Init(0) == 12 && !VPU_DeInit(0)); /* warm initialization */

	args.start = ring.offset + 1;
	CHECK(VPU_DecOpen(&stream.decoder, &args) == 3 && !VPU_GetOpenInstanceNum(0));
	args.start = stream.base = ring.offset;
	stream.user = ring.user;
	CHECK(!VPU_DecOpen(&stream.decoder, &args) && stream.decoder);
	CHECK(VPU_GetOpenInstanceNum(0) == 1);
	check_sequence(&stream, ps.offset);
	CHECK(!vdi_allocate_dma_memory(0, &mv) && !vdi_allocate_dma_memory(0, &frames));
	w->mv = mv.offset;
	/* The factory OMX client obtains additional scratch space outside
	 * VDI's 3 MiB. Use anonymous RAM and an unrelated opaque VM token.
	 */
	slice.user = mmap(0, slice.size, 3, 0x22, -1, 0);
	CHECK(slice.user != (void *)-1 && !vdi_attach_dma_memory(0, &slice));
	w->slice = slice.offset;
	check_picture(stream.decoder, frames.offset, slice.offset);
	check_stream(&stream);
	CHECK(!VPU_DecClose(stream.decoder) && !VPU_GetOpenInstanceNum(0));
	CHECK(waitpid(child, &status, 0) == child && !status);
	/* DecClose releases the attached slice, MV and parameter-set slots.
	 * Only the ring and caller-supplied frame array remain ours.
	 */
	CHECK(mprotect(slice.user, 4096, 0) == -1 && *__errno_location() == 12);
	vdi_free_dma_memory(0, &frames);
	vdi_free_dma_memory(0, &ring);
	struct buffer probe = { .size = PS_BYTES + 3 * 16384 };
	CHECK(!vdi_allocate_dma_memory(0, &probe) && probe.offset == ps.offset);
	vdi_free_dma_memory(0, &probe);
	CHECK(!VPU_DeInit(0) && !vdi_release(0));
	*w = (struct workspace){0};
	SAY("AVH-VPU-AVC-PASS");
	check_pixels(&captured[0][0], sizeof(captured),
		     "AVH-VIDEO width=64 height=64 frames=120 adler32=49653d87\n");
	SAY("AVH-VPU-STREAM-PASS");
}
