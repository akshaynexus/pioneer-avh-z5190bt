// SPDX-License-Identifier: GPL-2.0-only
/* ARM-only VExpress test. Run on the stock loader with a private LAN9118. */
#include <linux/in.h>
#include <asm/socket.h>

extern int socket(int, int, int);
extern int bind(int, const void *, unsigned int);
extern int connect(int, const void *, unsigned int);
extern int setsockopt(int, int, int, const void *, unsigned int);
extern int read(int, void *, unsigned int), write(int, const void *, unsigned int);
extern int close(int);
extern int snprintf(char *, unsigned int, const char *, ...);
extern int *__errno_location(void);
extern void _exit(int) __attribute__((noreturn));

#define STR1(x) #x
#define STR(x) STR1(x)
#define SAY(s) write(1, s "\n", sizeof(s))
#define CHECK(c) do { if (!(c)) { SAY("UDP failure at " STR(__LINE__) " " #c); _exit(1); } } while (0)

/* Exercise sub-word transfers, minimum Ethernet padding, FIFO alignment
 * and every final-byte position up to the unfragmented IPv4 MTU.
 */
static const unsigned int lengths[] = {
	1, 2, 3, 4, 17, 18, 19, 20, 63, 64, 65, 127, 255, 511, 1024, 1468,
	1469, 1470, 1471, 1472,
};

static unsigned char pattern(unsigned int seq, unsigned int pos)
{
	return seq + pos * 37 + (pos >> 8);
}

void _start(void)
{
	const struct sockaddr_in local = {
		.sin_family = 2,
		.sin_port = __builtin_bswap16(31999),
		.sin_addr = { __builtin_bswap32(0xc0000201) },
	};
	const struct sockaddr_in remote = {
		.sin_family = 2,
		.sin_port = __builtin_bswap16(32000),
		.sin_addr = { __builtin_bswap32(0xc0000202) },
	};
	const long timeout[2] = { 3, 0 };
	unsigned char data[1500];
	int fd = socket(2, 2, 0);

	CHECK(fd >= 0);
	CHECK(!setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO_OLD, timeout, sizeof(timeout)));
	CHECK(!setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO_OLD, timeout, sizeof(timeout)));
	CHECK(!bind(fd, &local, sizeof(local)));
	CHECK(!connect(fd, &remote, sizeof(remote)));
	for (unsigned int base = 0; base < 80; base += 4) {
		unsigned int seen = 0;

		for (unsigned int seq = base; seq < base + 4; seq++) {
			unsigned int n = lengths[seq % 20];

			for (unsigned int i = 0; i < n; i++)
				data[i] = pattern(seq, i);
			CHECK(write(fd, data, n) == (int)n);
		}
		/* UDP may deliver these four replies in any order. A full
		 * bitmap and the payload check detect every missing byte.
		 */
		for (unsigned int count = 0; count < 4; count++) {
			int got = read(fd, data, sizeof(data));
			unsigned int seq = got > 0 ? data[0] ^ 0xa5 : 0xff;
			unsigned int n = lengths[seq % 20];

			if (seq / 4 != base / 4 || got != (int)n || (seen & (1U << (seq % 4)))) {
				char msg[128];
				int size;

				size = snprintf(msg, sizeof(msg),
						"UDP base %u mask %x got %d sequence %u errno %d\n",
						base, seen, got, seq,
						got < 0 ? *__errno_location() : 0);
				if (size > 0 && (unsigned int)size < sizeof(msg))
					write(1, msg, size);
				_exit(1);
			}
			seen |= 1U << (seq % 4);
			for (unsigned int i = 0; i < n; i++)
				CHECK(data[i] == (pattern(seq, i) ^ 0xa5));
		}
		CHECK(seen == 15);
	}
	CHECK(!close(fd));
	_exit(0);
}
