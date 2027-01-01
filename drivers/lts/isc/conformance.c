// SPDX-License-Identifier: GPL-2.0-only
// Executed as ARM userspace with the original /usr/lib/libisc.so and glibc.
// No host SDK or stubbed ISC functions are involved.
typedef unsigned int u32;
typedef unsigned char u8;

struct memory {
	unsigned short block, reserved;
	u32 bytes, offset;
	u8 *address;
};

extern int ISC_write(u32, u32, const void *, u32);
extern int ISC_read(u32, void *, u32);
extern int ISC_alloc_mem(struct memory *, u32);
extern int ISC_free_mem(struct memory *);
extern void *ISC_attach_mem(struct memory *);
extern int ISC_detach_mem(struct memory *);
extern int ioctl(int, u32, ...);
extern void *mmap(void *, u32, int, int, int, u32);
extern int munmap(void *, u32);
extern int mprotect(void *, u32, int);
extern int fork(void), waitpid(int, int *, int), usleep(u32);
extern int pipe(int *);
extern unsigned int alarm(unsigned int);
extern int open(const char *, int, ...), close(int), read(int, void *, unsigned int);
extern int sscanf(const char *, const char *, ...);
extern int write(int, const void *, unsigned int);
extern int dprintf(int, const char *, ...);
struct timespec32 { u32 sec, nsec; };
extern int clock_gettime(int, struct timespec32 *);
extern void _exit(int) __attribute__((noreturn));

#define STR1(x) #x
#define STR(x) STR1(x)
#define SAY(s) write(1, s "\n", sizeof(s))
#define CHECK(c) do { if (!(c)) { SAY("ISC FAIL line " STR(__LINE__) " " #c); _exit(1); } } while (0)

/* Guest wall time is diagnostic only. Unsigned elapsed times tolerate
 * a wrapping microsecond counter during a run.
 */
static u32 now_us(void)
{
	struct timespec32 t;

	CHECK(clock_gettime(1, &t) == 0); /* CLOCK_MONOTONIC */
	return t.sec * 1000000U + t.nsec / 1000;
}

struct vector { u32 route, length, capacity; int tx, rx; };
struct mem_step { u32 index, pages, block; };
struct attach_step { u32 allocated, bytes; int rc; u32 offset; };
struct irq_step { u32 route, sent, ack; };
#include "vectors.h"

struct vm_state {
	u32 tx_head, tx_tail, rx_head, rx_tail;
	u32 locks, sent, ack, irq[5], retries, slot_generation;
};

static struct vm_state snapshot(void)
{
	struct vm_state s;
	char buf[192];
	int fd = open("/sys/class/isc/isc/vm_state", 0);

	CHECK(fd >= 0);
	int n = read(fd, buf, sizeof(buf) - 1);
	CHECK(n > 0 && close(fd) == 0);
	buf[n] = 0;
	CHECK(sscanf(buf, "%u %u %u %u %u %x %x %u %u %u %u %u %u %u",
		     &s.tx_head, &s.tx_tail, &s.rx_head, &s.rx_tail,
		     &s.locks, &s.sent, &s.ack, &s.irq[0], &s.irq[1], &s.irq[2],
		     &s.irq[3], &s.irq[4], &s.retries, &s.slot_generation) == 14);
	CHECK(!s.locks && s.tx_head == s.tx_tail && s.tx_tail == s.rx_tail);
	return s;
}

/* A timed retry proves the read blocked, regardless of which process
 * ran first after fork.
 */
static void wait_for_retry(u32 retries)
{
	for (u32 n = 0; snapshot().retries == retries; n++) {
		CHECK(n < 1000);
		usleep(1000);
	}
}

static void check_notifications(void)
{
	_Static_assert(sizeof(irq_steps) / sizeof(irq_steps[0]) == 5, "stock IRQ count");
	for (u32 i = 0; i < 5; i++) {
		const struct irq_step *step = &irq_steps[i];
		struct vm_state before = snapshot();
		u8 in = 0x80 + i, out = 0;

		CHECK(ISC_write(0, step->route, &in, 1) == 1);
		struct vm_state after = snapshot();
		CHECK(after.sent == step->sent && after.ack == step->ack);
		CHECK(after.rx_head == before.rx_head && after.rx_tail == (before.rx_tail + 3) % 4096);
		for (u32 j = 0; j < 5; j++)
			CHECK(after.irq[j] == before.irq[j] + (j == i));
		CHECK(ISC_read(step->route, &out, 1) == 1 && out == in);

		// Prove the reader entered its retry loop before sending a
		// class-zero message. No interrupt can wake this read.
		int child = fork(), status;
		CHECK(child >= 0);
		if (!child) {
			alarm(3);
			out = 0;
			_exit(ISC_read(step->route, &out, 1) != 1 || out != in);
		}
		wait_for_retry(after.retries);
		CHECK(ISC_write(0, step->route & 31, &in, 1) == 1);
		CHECK(waitpid(child, &status, 0) == child && !status);
		struct vm_state done = snapshot();
		CHECK(done.rx_head == done.rx_tail);
		CHECK(done.sent == after.sent && done.ack == after.ack);
		for (u32 j = 0; j < 5; j++)
			CHECK(done.irq[j] == after.irq[j]);
	}
	SAY("AVH-ISC-IRQ-PASS");
}

static void check_memory(void)
{
	struct memory slots[6] = {0};

	_Static_assert(sizeof(mem_steps) / sizeof(mem_steps[0]) == 22, "stock memory steps");
	for (u32 i = 0; i < sizeof(mem_steps) / sizeof(mem_steps[0]); i++) {
		const struct mem_step *step = &mem_steps[i];
		struct memory *m = &slots[step->index];

		if (!step->pages) {
			CHECK(m->block == step->block);
			CHECK(ISC_free_mem(m) == 0);
			continue;
		}
		CHECK(ISC_alloc_mem(m, step->pages * 4096) == 0);
		CHECK(m->block == step->block);
		u8 *p = ISC_attach_mem(m);
		CHECK(p && p == m->address && m->offset == step->block * 4096);
		CHECK(p[0] == 0 && p[m->bytes - 1] == 0);
		p[0] = 0x73;
		p[m->bytes - 1] = 0x18;
		CHECK(ISC_detach_mem(m) == 0);
	}
	SAY("Gerda ISC: 22 stock memory operations matched");
}

static void check_attachments(void)
{
	struct memory m = {0};

	_Static_assert(sizeof(attach_steps) / sizeof(attach_steps[0]) == 12, "stock lengths");
	CHECK(ISC_alloc_mem(&m, 4097) == -1);
	for (u32 i = 0; i < sizeof(attach_steps) / sizeof(attach_steps[0]); i++) {
		const struct attach_step *step = &attach_steps[i];

		CHECK(ISC_alloc_mem(&m, step->allocated) == 0);
		struct memory payload = { .block = m.block, .bytes = step->bytes };
		u8 *p = ISC_attach_mem(&payload);
		CHECK(payload.offset == step->offset);
		if (step->rc) {
			CHECK((int)p == step->rc);
			CHECK(ISC_free_mem(&payload) == -1);
			CHECK(ISC_free_mem(&m) == 0);
			continue;
		}
		CHECK(p && p == payload.address && (u32)p < 0xc0000000U);
		CHECK((int)ISC_attach_mem(&payload) == -3);
		CHECK(ISC_free_mem(&payload) == -3);
		p[step->bytes - 1] = 0x38;
		CHECK(ISC_detach_mem(&payload) == 0);
		CHECK(ISC_detach_mem(&payload) == -1);
		// A second attachment using the allocation length sees the payload.
		p = ISC_attach_mem(&m);
		CHECK(p && p == m.address && p[step->bytes - 1] == 0x38);
		CHECK(ISC_detach_mem(&m) == 0);
		CHECK(ISC_free_mem(&payload) == 0);
	}
	SAY("Gerda ISC: 12 stock attachment lengths matched");
}

/* funcmng.rs supplies the descriptor, three length/offset pairs and reply
 * from the 8.11 call sites. Repeat the exchange through stock libisc.so.
 */
static void check_handoff(void)
{
	struct packet {
		u8 header[6];
		unsigned short length;
		struct memory mem;
		u8 fields[10];
		struct { u8 length, offset; } part[3];
		u8 trailer[8];
	} tx;
	struct memory allocated = {0};
	union {
		struct packet packet;
		u8 bytes[128];
	} rx;
	int status;

	_Static_assert(sizeof(tx) == sizeof(handoff_packet) &&
		       __builtin_offsetof(struct packet, mem) == 8 &&
		       __builtin_offsetof(struct packet, part) == 34,
		       "funcmng descriptor layout");
	__builtin_memcpy(&tx, handoff_packet, sizeof(tx));
	CHECK(ISC_alloc_mem(&allocated, HANDOFF_ALLOCATION) == 0);
	CHECK(allocated.block == tx.mem.block);
	u8 *p = ISC_attach_mem(&allocated);
	CHECK(p && p == allocated.address && (u32)p < 0xc0000000U);
	struct memory short_desc = { .block = allocated.block, .bytes = 4096 };
	CHECK(ISC_free_mem(&short_desc) == -3);
	CHECK((int)ISC_attach_mem(&short_desc) == -1);
	CHECK(ISC_free_mem(&short_desc) == -3);
	for (u32 j = 0; j < 192; j++)
		p[j] = j ^ 0x71;
	p[4095] = 0x34;
	p[4103] = 0x56;
	CHECK(ISC_detach_mem(&allocated) == 0);
	CHECK(ISC_free_mem(&short_desc) == -1);
	CHECK(ISC_write(0, 1, &tx, tx.length) == tx.length);
	int child = fork();
	CHECK(child >= 0);
	if (!child) {
		struct memory *m = &rx.packet.mem;
		int n = ISC_read(1, rx.bytes, sizeof(rx.bytes));

		CHECK(n == sizeof(tx) && rx.packet.length == n);
		for (u32 i = 0; i < sizeof(tx); i++)
			CHECK(rx.bytes[i] == handoff_packet[i]);
		CHECK(m->block == tx.mem.block && m->bytes == 4104 && !m->offset && !m->address);
		p = ISC_attach_mem(m);
		CHECK(p && p == m->address && (u32)p < 0xc0000000U);
		CHECK(p[0] == 0x71 && p[4095] == 0x34 && p[4103] == 0x56);
		for (u32 i = 0; i < 3; i++) {
			u32 start = rx.packet.part[i].offset, len = rx.packet.part[i].length;

			CHECK(start + len <= 192);
			for (u32 j = start; j < start + len; j++)
				CHECK(p[j] == (j ^ 0x71));
		}
		CHECK(ISC_detach_mem(m) == 0 && ISC_free_mem(m) == 0);
		CHECK(ISC_write(0, 0, handoff_reply, sizeof(handoff_reply)) == sizeof(handoff_reply));
		_exit(0);
	}
	CHECK(waitpid(child, &status, 0) == child && !status);
	CHECK(ISC_read(0, rx.bytes, sizeof(rx.bytes)) == sizeof(handoff_reply));
	for (u32 i = 0; i < sizeof(handoff_reply); i++)
		CHECK(rx.bytes[i] == handoff_reply[i]);
	CHECK(ISC_free_mem(&tx.mem) == -1);
	SAY("AVH-ISC-HANDOFF-PASS");
}

/* Sort after timing. All samples use guest CLOCK_MONOTONIC. */
static void report_latency(const char *name, u32 *samples, u32 n)
{
	u32 total = 0;

	for (u32 i = 0; i < n; i++) {
		u32 value = samples[i], j = i;

		total += value;
		while (j && samples[j - 1] > value) {
			samples[j] = samples[j - 1];
			j--;
		}
		samples[j] = value;
	}
	dprintf(1, "AVH-ISC-%s-TIMING samples=%u p50_us=%u p95_us=%u total_us=%u\n",
		name, n, samples[(n - 1) / 2], samples[(95 * n - 1) / 100], total);
}

static u8 *map_payload(struct memory *m)
{
	u8 *p = ISC_attach_mem(m);

	CHECK(p && p == m->address && (u32)p < 0xc0000000U);
	return p;
}

/* Two live processes take turns mapping the same payload. Unlike funcmng's
 * nonblocking drain, this latency test uses a distinct IRQ in each direction.
 */
static void check_roundtrips(void)
{
	enum { COUNT = 64, REQUEST = 0x10000001, REPLY = 0x20000000 };
	struct memory m = {0};
	u32 samples[COUNT], token;
	int status;

	CHECK(!ISC_alloc_mem(&m, HANDOFF_ALLOCATION));
	m.bytes = 4104;
	int child = fork();
	CHECK(child >= 0);
	alarm(12);
	if (!child) {
		for (u32 i = 0; i < COUNT; i++) {
			CHECK(ISC_read(REQUEST, &token, sizeof(token)) == sizeof(token) && token == i);
			u8 *p = map_payload(&m);

			CHECK(p[0] == i && p[4095] == 255 - i && p[4103] == i);
			p[4103]++;
			CHECK(!ISC_detach_mem(&m));
			CHECK(ISC_write(0, REPLY, &i, sizeof(i)) == sizeof(i));
		}
		/* The descriptor must outlive both the original process and
		 * its last VMA. A receiver may already have the queued ID.
		 */
		struct memory late = {0};
		CHECK(!ISC_alloc_mem(&late, 4096));
		map_payload(&late)[4095] = 0xda;
		late.address = 0;
		late.offset = 0;
		CHECK(ISC_write(0, 6, &late, sizeof(late)) == sizeof(late));
		_exit(0);
	}
	for (u32 i = 0; i < COUNT; i++) {
		u32 start = now_us();
		u8 *p = map_payload(&m);

		CHECK(p[4103] == i);
		p[0] = i;
		p[4095] = 255 - i;
		CHECK(!ISC_detach_mem(&m));
		CHECK(ISC_write(0, REQUEST, &i, sizeof(i)) == sizeof(i));
		CHECK(ISC_read(REPLY, &token, sizeof(token)) == sizeof(token) && token == i);
		samples[i] = now_us() - start;
	}
	CHECK(waitpid(child, &status, 0) == child && !status);
	alarm(0);
	CHECK(map_payload(&m)[4103] == COUNT);
	CHECK(!ISC_detach_mem(&m) && !ISC_free_mem(&m));
	CHECK(ISC_read(6, &m, sizeof(m)) == sizeof(m));
	CHECK(m.bytes == 4096 && !m.address && !m.offset);
	CHECK(map_payload(&m)[4095] == 0xda);
	CHECK(!ISC_detach_mem(&m) && !ISC_free_mem(&m));
	report_latency("IPC", samples, COUNT);
	SAY("AVH-ISC-IPC-PASS");
}

/* Keep all 128 pending slots occupied by channel 1 while channel 2
 * waits in the FIFO. No new doorbell is sent after the reader blocks.
 */
static void check_slots(void)
{
	enum { COUNT = 16 };
	int go[2], done[2], status;
	u32 samples[COUNT];
	u8 byte = 0x36;

	CHECK(!pipe(go) && !pipe(done));
	for (int i = 0; i < 128; i++)
		CHECK(ISC_write(0, 1, &byte, 1) == 1);
	int child = fork();
	CHECK(child >= 0);
	alarm(12);
	if (!child) {
		CHECK(!close(go[1]) && !close(done[0]));
		for (u32 i = 0; i < COUNT; i++) {
			u32 seq, end;

			CHECK(read(go[0], &byte, 1) == 1);
			CHECK(ISC_read(0x10000002, &seq, sizeof(seq)) == sizeof(seq));
			end = now_us();
			CHECK(seq == i && write(done[1], &end, sizeof(end)) == sizeof(end));
		}
		_exit(0);
	}
	CHECK(!close(go[0]) && !close(done[1]));
	for (u32 i = 0; i < COUNT; i++) {
		struct vm_state before = snapshot();
		u32 start, end;

		if (i)
			CHECK(ISC_write(0, 1, &byte, 1) == 1);
		CHECK(ISC_write(0, 2, &i, sizeof(i)) == sizeof(i));
		CHECK(write(go[1], &byte, 1) == 1);
		wait_for_retry(before.retries);
		start = now_us();
		CHECK(ISC_read(1, &byte, 1) == 1 && byte == 0x36);
		CHECK(read(done[0], &end, sizeof(end)) == sizeof(end));
		samples[i] = end - start;
		struct vm_state after = snapshot();
		CHECK(after.slot_generation == before.slot_generation + 1);
		CHECK(after.rx_head == after.rx_tail);
		for (u32 j = 0; j < 5; j++)
			CHECK(after.irq[j] == before.irq[j]);
	}
	CHECK(waitpid(child, &status, 0) == child && !status);
	alarm(0);
	CHECK(!close(go[1]) && !close(done[0]));
	for (int i = 1; i < 128; i++)
		CHECK(ISC_read(1, &byte, 1) == 1 && byte == 0x36);
	CHECK(ISC_read(1, &byte, 1) == -5 && ISC_read(2, &byte, 1) == -5);
	report_latency("SLOT", samples, COUNT);
	SAY("AVH-ISC-SLOT-PASS");
}

/* Stress the VM descriptor limit separately from the ARM reference runs. */
static void check_limits(void)
{
	struct memory slots[128] = {0}, extra = {0};

	for (u32 i = 0; i < 128; i++) {
		CHECK(ISC_alloc_mem(&slots[i], 4096) == 0);
		CHECK(slots[i].block == i + 1);
	}
	CHECK(ISC_alloc_mem(&extra, 4096) == -4);
	for (u32 i = 0; i < 128; i += 2)
		CHECK(ISC_free_mem(&slots[i]) == 0);
	for (u32 i = 0; i < 128; i += 2) {
		CHECK(ISC_alloc_mem(&slots[i], 4096) == 0);
		CHECK(slots[i].block == 127 - i);
	}
	for (u32 i = 0; i < 128; i++)
		CHECK(ISC_free_mem(&slots[i]) == 0);
	CHECK(ISC_alloc_mem(&extra, 129 * 4096) == 0 && extra.block == 1);
	struct memory interior = { .block = 2, .bytes = 4096 };
	CHECK(ISC_free_mem(&interior) == -1);
	CHECK(ISC_free_mem(&extra) == 0);
}

/* A descriptor must authorize exactly one shared, non-executable mapping.
 * Exercise the lower-level ABI behind libisc, including an abandoned PRE.
 */
static void check_map_guards(void)
{
	struct memory m = {0};
	int fd = open("/dev/isc", 2), other = open("/dev/isc", 2);

	CHECK(fd >= 0 && other >= 0 && ISC_alloc_mem(&m, 8192) == 0);
	CHECK(ioctl(fd, 0xc0105c13, &m) == 0);
	CHECK(m.offset == (u32)m.block * 4096);
	CHECK(ioctl(other, 0xc0105c16, &m) == -1);
	CHECK(mmap(0, 8192, 3, 1, other, m.offset) == (void *)-1);
	CHECK(mmap(0, 8192, 3, 1, fd, 0) == (void *)-1);
	CHECK(mmap(0, 4096, 3, 1, fd, m.offset + 4096) == (void *)-1);
	CHECK(mmap(0, 4096, 3, 1, fd, m.offset) == (void *)-1);
	CHECK(mmap(0, 8192, 3, 2, fd, m.offset) == (void *)-1);
	CHECK(mmap(0, 8192, 7, 1, fd, m.offset) == (void *)-1);
	CHECK(ioctl(fd, 0xc0105c15, &m) == -1);
	CHECK(ISC_free_mem(&m) == -3);
	CHECK(close(fd) == 0 && close(other) == 0);
	u8 *mapped = ISC_attach_mem(&m);
	CHECK(mapped && mapped == m.address && (u32)mapped < 0xc0000000U);
	CHECK(ISC_detach_mem(&m) == 0 && ISC_free_mem(&m) == 0);
	SAY("AVH-ISC-MAP-GUARD-PASS");
}

/* Leave multiple attach PREs and a detach PRE unfinished on one file.
 * A different file's PRE must survive close and a middle POST must
 * unlink only its own transaction.
 */
static void check_rollback(void)
{
	struct memory m[5] = {0};
	int fd = open("/dev/isc", 2), other = open("/dev/isc", 2);

	CHECK(fd >= 0 && other >= 0);
	for (u32 i = 0; i < 5; i++)
		CHECK(ISC_alloc_mem(&m[i], 4096) == 0);
	u8 *p = ISC_attach_mem(&m[3]);
	CHECK(p && p == m[3].address && (u32)p < 0xc0000000U);
	p[0] = 0xfe;
	for (u32 i = 0; i < 3; i++)
		CHECK(ioctl(fd, 0xc0105c13, &m[i]) == 0);
	CHECK(ioctl(fd, 0xc0105c14, &m[3]) == 0);
	CHECK(ioctl(other, 0xc0105c13, &m[4]) == 0);
	CHECK(ioctl(fd, 0xc0105c16, &m[1]) == 0);
	CHECK(ISC_free_mem(&m[1]) == 0);
	CHECK(close(fd) == 0);
	CHECK(ISC_free_mem(&m[0]) == 0 && ISC_free_mem(&m[2]) == 0);
	CHECK(ISC_free_mem(&m[3]) == -3 && p[0] == 0xfe);
	CHECK(ISC_detach_mem(&m[3]) == 0 && ISC_free_mem(&m[3]) == 0);
	CHECK(ISC_free_mem(&m[4]) == -3);
	CHECK(close(other) == 0 && ISC_free_mem(&m[4]) == 0);
	SAY("AVH-ISC-ROLLBACK-PASS");
}

/* An exiting client can lose all mappings before calling ISC_detach_mem.
 * A partial unmap must keep the remaining page busy until the last VMA
 * disappears. Ownership of the allocation stays with the Linux clients.
 */
static void check_exit(void)
{
	struct memory m = {0};
	int status;

	CHECK(ISC_alloc_mem(&m, 8192) == 0);
	int child = fork();
	CHECK(child >= 0);
	if (!child) {
		u8 *p = ISC_attach_mem(&m);

		CHECK(p && p == m.address && (u32)p < 0xc0000000U);
		CHECK(munmap(p, 4096) == 0);
		CHECK(ISC_free_mem(&m) == -3);
		p[4096] = 0xbc;
		_exit(0);
	}
	CHECK(waitpid(child, &status, 0) == child && !status);
	u8 *p = ISC_attach_mem(&m);
	CHECK(p && p == m.address && (u32)p < 0xc0000000U);
	CHECK(p[4096] == 0xbc);
	CHECK(ISC_detach_mem(&m) == 0 && ISC_free_mem(&m) == 0);
	SAY("AVH-ISC-EXIT-PASS");
}

/* A split descriptor has a writable ID and length but a read-only result
 * page. Reject it without allocating a block or leaving a PRE behind.
 */
static void check_copyout(void)
{
	u8 *pages = mmap(0, 8192, 3, 0x22, -1, 0); /* private, anonymous */
	int fd = open("/dev/isc", 2);
	struct memory good = {0};

	CHECK(pages != (void *)-1 && fd >= 0);
	struct memory *m = (struct memory *)(pages + 4096 - 8);
	m->bytes = 4096;
	CHECK(mprotect(pages + 4096, 4096, 1) == 0);
	CHECK(ioctl(fd, 0xc0105c11, m) == -1 && !m->block);
	CHECK(ISC_alloc_mem(&good, 4096) == 0 && good.block == 1);
	m->block = good.block;
	CHECK(ioctl(fd, 0xc0105c13, m) == -1);
	CHECK(mprotect(pages + 4096, 4096, 3) == 0);
	u8 *p = ISC_attach_mem(m);
	CHECK(p && p == m->address && (u32)p < 0xc0000000U);
	CHECK(ISC_detach_mem(m) == 0 && ISC_free_mem(m) == 0);
	CHECK(close(fd) == 0 && munmap(pages, 8192) == 0);
	SAY("AVH-ISC-COPYOUT-PASS");
}

void _start(void)
{
	u8 in[129], out[129];
	struct memory m = {0}, n = {0};
	int child, status, count;

	for (u32 i = 0; i < sizeof(in); i++)
		in[i] = (u8)(i * 11 + 13);
	CHECK(ISC_read(7, out, 1) == -5);
	CHECK(ISC_write(1, 7, in, 1) == -1);
	CHECK(ISC_write(0, 32, in, 1) == -1);
	CHECK(ISC_write(0, 0x60000007, in, 1) == -1);
	CHECK(ISC_write(0, 7, in, 129) == -1);
	CHECK(ISC_read(7, out, 129) == -1);

	// Every channel, all sizes and notification classes, many ring wraps.
	_Static_assert(sizeof(vectors) / sizeof(vectors[0]) == 2064, "reference count");
	u32 started = now_us();
	for (u32 i = 0; i < sizeof(vectors) / sizeof(vectors[0]); i++) {
		const struct vector *v = &vectors[i];

		out[v->rx] = 0xa5;
		in[0] = i;
		CHECK(ISC_write(0, v->route, in, v->length) == v->tx);
		CHECK(ISC_read(v->route, out, v->capacity) == v->rx);
		CHECK(out[v->rx] == 0xa5);
		for (int j = 0; j < v->rx; j++)
			CHECK(in[j] == out[j]);
	}
	u32 messages_us = now_us() - started;
	SAY("AVH-ISC 2064 stock vectors matched");
	struct vm_state sent = snapshot();
	CHECK(sent.tx_tail == 1056 && sent.rx_head == 1056);
	for (u32 i = 0; i < 5; i++)
		CHECK(sent.irq[i] == 344);
	for (u32 i = 0; i < sizeof(burst); i++) {
		in[0] = i;
		CHECK(ISC_write(0, 19, in, burst[i]) == burst[i]);
	}
	CHECK(ISC_write(0, 0x50000013, in, 0) == -4);
	struct vm_state full = snapshot();
	CHECK(full.tx_tail == 1054 && full.rx_head == 1056);
	for (u32 i = 0; i < 5; i++)
		CHECK(full.irq[i] == sent.irq[i]);
	for (u32 i = 0; i < sizeof(burst); i++) {
		CHECK(ISC_read(19, out, 128) == burst[i]);
		CHECK(out[0] == i);
		for (u32 j = 1; j < burst[i]; j++)
			CHECK(out[j] == in[j]);
	}
	CHECK(ISC_read(19, out, 128) == -5);
	check_notifications();
	CHECK(ISC_write(0, 9, in, 7) == 7);
	CHECK(ISC_write(0, 1, in + 1, 28) == 28);
	CHECK(ISC_read(1, out, 8) == 8 && out[0] == in[1]);
	CHECK(ISC_read(9, out, 7) == 7 && out[0] == in[0]);
	CHECK(ISC_read(1, out, 8) == -5);
	for (count = 0; count < 1000; count++) {
		int rc = ISC_write(0, 19, in, 128);
		if (rc == -4)
			break;
		CHECK(rc == 128);
	}
	CHECK(count > 0 && count < 1000);
	while (count--)
		CHECK(ISC_read(19, out, 128) == 128);

	u32 retries = snapshot().retries;
	child = fork();
	CHECK(child >= 0);
	if (!child) {
		wait_for_retry(retries);
		_exit(ISC_write(0, 0x3000000c, in, 12) != 12);
	}
	alarm(3);
	out[0] = 0;
	CHECK(ISC_read(0x3000000c, out, 128) == 12 && out[0] == in[0]);
	alarm(0);
	CHECK(waitpid(child, &status, 0) == child && !status);
	check_slots();
	SAY("AVH-ISC-MESSAGES-PASS");

	CHECK(ISC_alloc_mem(&m, 0) == -1);
	CHECK(ISC_alloc_mem(&m, 8192) == 0);
	CHECK(ISC_alloc_mem(&n, 4096) == 0 && m.block != n.block);
	u8 *a = ISC_attach_mem(&m);
	CHECK(a && a == m.address && (u32)a < 0xc0000000U);
	a[0] = 18;
	a[8191] = 71;
	CHECK(ISC_free_mem(&m) == -3);
	CHECK(ISC_detach_mem(&m) == 0);
	child = fork();
	CHECK(child >= 0);
	if (!child) {
		u8 *b = ISC_attach_mem(&m);
		CHECK(b && b == m.address && b[0] == 18 && b[8191] == 71);
		b[8191] = 99;
		CHECK(ISC_detach_mem(&m) == 0);
		_exit(0);
	}
	CHECK(waitpid(child, &status, 0) == child && !status);
	a = ISC_attach_mem(&m);
	CHECK(a && a == m.address && a[8191] == 99);
	CHECK(ISC_detach_mem(&m) == 0);
	CHECK(ISC_free_mem(&m) == 0);
	CHECK(ISC_free_mem(&m) < 0);
	CHECK(ISC_free_mem(&n) == 0);
	check_memory();
	check_attachments();
	check_handoff();
	check_roundtrips();
	started = now_us();
	check_limits();
	u32 memory_us = now_us() - started;
	check_map_guards();
	check_rollback();
	check_exit();
	check_copyout();
	dprintf(1, "AVH-ISC-TIMING pairs=2064 messages_us=%u memory_ops=388 memory_us=%u\n",
		messages_us, memory_us);
	SAY("AVH-ISC-MEMORY-PASS");
	_exit(0);
}
