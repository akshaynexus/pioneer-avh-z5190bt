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
extern int fork(void), waitpid(int, int *, int), usleep(u32);
extern int write(int, const void *, unsigned int);
extern void _exit(int) __attribute__((noreturn));

#define STR1(x) #x
#define STR(x) STR1(x)
#define SAY(s) write(1, s "\n", sizeof(s))
#define CHECK(c) do { if (!(c)) { SAY("ISC FAIL line " STR(__LINE__) " " #c); _exit(1); } } while (0)

struct vector { u32 route, length, capacity; int tx, rx; };
#include "vectors.h"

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
	SAY("AVH-ISC 2064 stock vectors matched");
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

	child = fork();
	CHECK(child >= 0);
	if (!child) {
		usleep(10000);
		_exit(ISC_write(0, 0x3000000c, in, 12) != 12);
	}
	CHECK(ISC_read(0x3000000c, out, 128) == 12 && out[0] == in[0]);
	CHECK(waitpid(child, &status, 0) == child && !status);
	// Saturate all pending slots with one channel. The blocked reader
	// must make progress after a slot is released, without another write.
	for (int i = 0; i < 128; i++)
		CHECK(ISC_write(0, 1, in, 1) == 1);
	CHECK(ISC_write(0, 2, in, 2) == 2);
	child = fork();
	CHECK(child >= 0);
	if (!child)
		_exit(ISC_read(0x10000002, out, 2) != 2);
	usleep(20000);
	CHECK(ISC_read(1, out, 1) == 1);
	CHECK(waitpid(child, &status, 0) == child && !status);
	for (int i = 1; i < 128; i++)
		CHECK(ISC_read(1, out, 1) == 1);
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
	SAY("AVH-ISC-MEMORY-PASS");
	_exit(0);
}
