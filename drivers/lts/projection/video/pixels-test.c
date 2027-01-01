// SPDX-License-Identifier: LGPL-2.1-or-later
// Freestanding ARM test for the decoder's visible-sample and conversion code.
#include "pixels.h"

static uint8_t data[2 * MAX_ROW_BYTES + 16];

static uint32_t scalar_adler(uint32_t checksum, const uint8_t *p, int width)
{
	uint32_t a = checksum & 65535, b = checksum >> 16;
	for (int i = 0; i < width; i++) {
		a += p[i];
		b += a;
	}
	return b % 65521 << 16 | a % 65521;
}

static void finish(int code) __attribute__((noreturn));
static void finish(int code)
{
	register int number __asm__("r7") = 1; // Linux ARM exit
	register int result __asm__("r0") = code;
	__asm__ volatile("svc 0" : : "r"(number), "r"(result) : "memory");
	__builtin_unreachable();
}

static unsigned int clip(int x)
{
	int value = (x + 128) >> 8;
	return value < 0 ? 0 : value > 255 ? 255 : value;
}

static void colors(void)
{
	// BT.601 and BT.709 limited range followed by their full range variants.
	const int coefficients[][4] = {
		{409, 100, 208, 516}, {459, 55, 136, 541},
		{359, 88, 183, 454}, {403, 48, 120, 475}
	};
	for (int mode = 0; mode < 4; mode++) {
		const int *k = coefficients[mode];
		for (int high = 0; high < 2; high++) {
			struct yuv_matrix m = matrix_for(mode & 1, mode & 2, high);
			for (int width = 2; width <= 840; width += 2) {
				uint16_t out[2][842];
				const uint8_t *y = data + width % 16, *u = y + 2 * width;
				const uint8_t *v = u + width / 2;
				for (int row = 0; row < 2; row++)
					out[row][0] = out[row][width + 1] = 0xad87;
				draw_pair(out[0] + 1, out[1] + 1, y, y + width, u, v, width, m);
				for (int row = 0; row < 2; row++) {
					if (out[row][0] != 0xad87 || out[row][width + 1] != 0xad87)
						finish(2);
					for (int x = 0; x < width; x++) {
						int sample = y[row * width + x];
						int luma = mode & 2 ? 256 * sample : 298 * (sample - 16);
						int a = u[x / 2] - 128, b = v[x / 2] - 128;
						unsigned int r = clip(luma + k[0] * b);
						unsigned int g = clip(luma - k[1] * a - k[2] * b);
						unsigned int blue = clip(luma + k[3] * a);
						uint16_t expected = ((r >> 3) << (high ? 11 : 0)) |
							((g >> 2) << 5) | ((blue >> 3) << (high ? 0 : 11));
						if (out[row][x + 1] != expected)
							finish(3);
					}
				}
			}
		}
	}
}

void _start(void)
{
	uint32_t seed = 1, checksum = 1;
	for (int mode = 0; mode < 3; mode++) {
		for (unsigned int i = 0; i < sizeof(data); i++) {
			seed = seed * 1664525 + 1013904223;
			data[i] = mode == 0 ? 255 : mode == 1 ? 0 : seed >> 24;
		}
		for (int width = 1; width <= MAX_ROW_BYTES; width++) {
			const uint8_t *p = data + width % 16;
			uint32_t got = adler_row(checksum, p, width);
			if (got != scalar_adler(checksum, p, width))
				finish(1);
			checksum = got;
		}
		colors();
	}
	finish(0);
}
