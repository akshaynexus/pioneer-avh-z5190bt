// SPDX-License-Identifier: GPL-2.0-only
// Drive the original 8.11 libcom.so worker threads through libisc.so.
// No devices other than /dev/isc on the isolated VM are needed.
typedef unsigned char u8;
typedef unsigned int u32;

extern int ISC_write(u32, u32, const void *, u32);
extern int ISC_read(u32, void *, u32);
extern int close(int), pipe(int *), read(int, void *, u32), write(int, const void *, u32);
extern int dprintf(int, const char *, ...), usleep(u32);
extern unsigned int alarm(unsigned int);
extern void _exit(int) __attribute__((noreturn));
struct timespec32 { u32 sec, nsec; };
extern int clock_gettime(int, struct timespec32 *);

#define CHECK(c) do { if (!(c)) { dprintf(1, "ISC-COM FAIL line %u %s\n", __LINE__, #c); _exit(1); } } while (0)

/* The service constructor initializes its last pointer at +0x210b4.
 * The public message parameter and the queue entry are different objects.
 * Use only the exported methods to access the service.
 */
struct service { _Alignas(8) u8 opaque[0x210b8]; };
struct parameters { _Alignas(8) u32 word[20]; };
struct entry { u32 stream; u8 wire[128]; };
struct event { u8 type, reserved[3]; u32 error; };
typedef void (*callback)(u32, const struct event *, const struct parameters *, void *);
extern int eCInterCpuCom(struct service *);
extern int CInterCpuCom_eInit(struct service *, u32, u32, callback, void *);
extern int CInterCpuCom_eSend(struct service *, const struct parameters *);
extern int CInterCpuCom_eDelete(struct service *);
extern int CInterCpuCom_eClear(struct service *);
extern int CInterCpuCom_eGetSendChannel(u32, u32 *);
extern int CInterCpuCom_eGetReceiveChannel(u32, u32 *);
extern int CInterCpuCom_eCpu0SendMessage(struct service *, const struct entry *);

static struct service service;
static int result[2];
static u32 samples, elapsed;

static u32 now_us(void)
{
	struct timespec32 t;

	CHECK(!clock_gettime(1, &t));
	return t.sec * 1000000U + t.nsec / 1000;
}

/* Capture only initialized words while the library's callback frame lives.
 * The pipe is also the synchronization point with the receiving pthread.
 */
struct report {
	u32 stream, type, error, id, length, low, high, final;
};

static void received(u32 stream, const struct event *event, const struct parameters *p,
		     void *cookie)
{
	struct report r = { .stream = stream, .type = event->type, .error = event->error };

	CHECK(cookie == &service);
	if (!event->error) {
		CHECK(stream == p->word[0]);
		r.id = p->word[1];
		r.length = p->word[2];
		r.low = p->word[4];
		r.high = p->word[5];
		r.final = p->word[6];
	}
	CHECK(write(result[1], &r, sizeof(r)) == sizeof(r));
}

/* ISC_write returns -4 for a full ring. libcom waits 1 ms, retries once
 * and translates a second refusal to 0x40. Do this before starting its
 * receive thread so that no reader can make room in the meantime.
 */
static void full_ring(void)
{
	const struct entry msg = { .stream = 0, .wire = { 0x4e, 0x82 } };
	u8 data[128] = { 0x1f }, out[128];

	for (u32 i = 0; i < 31; i++)
		CHECK(ISC_write(0, 30, data, 128) == 128);
	CHECK(ISC_write(0, 30, data, 63) == 63);
	CHECK(CInterCpuCom_eCpu0SendMessage(&service, &msg) == 0x40);
	for (u32 i = 0; i < 32; i++)
		CHECK(ISC_read(30, out, sizeof(out)) == (i < 31 ? 128 : 63) && out[0] == 0x1f);
	CHECK(ISC_read(2, out, sizeof(out)) == -5);
	CHECK(!CInterCpuCom_eCpu0SendMessage(&service, &msg));
	CHECK(ISC_read(2, out, sizeof(out)) == 27 && out[0] == 0x4e && out[1] == 0x82);
}

static u32 get32(const u8 *p)
{
	return p[0] | (u32)p[1] << 8 | (u32)p[2] << 16 | (u32)p[3] << 24;
}

static void exchange(u32 stream, u32 mode)
{
	u32 tx, rx;
	struct parameters p = { .word = { stream, 0xffffaaaa, 128, 0, 0, 0, 0, 3, 1, 7 } };
	struct report r;
	u8 buf[128];

	CHECK(!CInterCpuCom_eGetSendChannel(stream, &tx) && tx == 2 + 2 * stream);
	CHECK(!CInterCpuCom_eGetReceiveChannel(stream, &rx) && rx == tx + 1);
	CHECK(CInterCpuCom_eSend(&service, &p) == 1);
	CHECK(!CInterCpuCom_eInit(&service, stream, mode, received, &service));
	CHECK(CInterCpuCom_eInit(&service, stream, mode, received, &service) == 1);
	p.word[7] = 15;
	CHECK(CInterCpuCom_eSend(&service, &p) == 2);
	p.word[7] = 3;
	for (u32 i = 0; i < 4; i++) {
		u32 start = now_us();
		int n;

		p.word[2] = 0x200 + i;
		p.word[4] = 0x31415920 + i;
		p.word[5] = 0x87654321;
		p.word[6] = i == 3 && !mode;
		CHECK(!CInterCpuCom_eSend(&service, &p));
		do {
			n = ISC_read(tx, buf, sizeof(buf));
			if (n == -5)
				usleep(100);
		} while (n == -5);
		CHECK(n == (stream == 5 ? 41 : 27));
		CHECK(get32(buf) == (p.word[6] ? 0xffffeeee : p.word[1]));
		CHECK(get32(buf + 4) == (p.word[6] ? 0 : p.word[2]));
		CHECK(get32(buf + 8) == p.word[4] && get32(buf + 12) == p.word[5]);
		CHECK(buf[16] == p.word[6] && buf[17] == 3 && buf[18] == 1);
		/* A release is an ID and length. The other direction returns
		 * the entire 27-byte record for the first five streams.
		 */
		u32 size = mode ? 27 : 8;
		if (mode && !i) {
			buf[17] = 0xff;
			CHECK(ISC_write(0, rx, buf, size) == (int)size);
			CHECK(read(result[0], &r, sizeof(r)) == sizeof(r));
			CHECK(r.stream == stream && r.type == mode && r.error == 2);
			buf[17] = 3;
		}
		CHECK(ISC_write(0, rx, buf, size) == (int)size);
		CHECK(read(result[0], &r, sizeof(r)) == sizeof(r));
		CHECK(r.stream == stream && r.type == mode && !r.error);
		CHECK(r.id == get32(buf) && r.length == get32(buf + 4) && r.final == p.word[6]);
		CHECK(r.low == (mode ? p.word[4] : 0) && r.high == (mode ? p.word[5] : 0));
		if (!mode || i) {
			elapsed += now_us() - start;
			samples++;
		}
	}
	/* eDelete flushes, disables and joins both workers before freeing
	 * their queue. Reinitialize this same instance for the next stream.
	 */
	CHECK(!CInterCpuCom_eDelete(&service));
	CHECK(CInterCpuCom_eClear(&service) == 1);
	CHECK(ISC_read(tx, buf, sizeof(buf)) == -5 && ISC_read(rx, buf, sizeof(buf)) == -5);
}

void _start(void)
{
	u32 channel;

	alarm(20);
	CHECK(!pipe(result));
	CHECK(!eCInterCpuCom(&service));
	CHECK(CInterCpuCom_eInit(&service, 6, 0, received, &service) == 2);
	CHECK(CInterCpuCom_eInit(&service, 0, 2, received, &service) == 2);
	CHECK(CInterCpuCom_eGetSendChannel(6, &channel) == 2);
	CHECK(CInterCpuCom_eGetReceiveChannel(6, &channel) == 2);
	full_ring();
	for (u32 i = 0; i < 6; i++)
		exchange(i, 0);
	for (u32 i = 0; i < 5; i++)
		exchange(i, 1);
	CHECK(!close(result[0]) && !close(result[1]));
	alarm(0);
	dprintf(1, "AVH-ISC-COM-TIMING samples=%u total_us=%u\n", samples, elapsed);
	dprintf(1, "AVH-ISC-COM-PASS\n");
	_exit(0);
}
