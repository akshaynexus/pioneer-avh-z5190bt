// SPDX-License-Identifier: LGPL-2.1-or-later
// Cortex-A9 NEON, ARMv7 little-endian. All source loads are byte-aligned.
#ifndef AVH_VIDEO_PIXELS_H
#define AVH_VIDEO_PIXELS_H
#include <arm_neon.h>

enum { MAX_ROW_BYTES = 2048 };

static inline uint32_t sum4(uint32x4_t v)
{
	uint32x2_t halves = vadd_u32(vget_low_u32(v), vget_high_u32(v));
	return vget_lane_u32(vpadd_u32(halves, halves), 0);
}

// For each 16-byte group the first sum adds all bytes. The second sum
// adds 16 times the preceding first sum and the bytes weighted 16..1.
// The 2048-pixel limit keeps even a pair of column sums below 65536.
static inline uint32_t adler_row(uint32_t checksum, const uint8_t *p, int width)
{
	const uint16x8_t weight = {8, 7, 6, 5, 4, 3, 2, 1};
	uint32_t a = checksum & 65535u, b = checksum >> 16;
	uint16x8_t lo = vdupq_n_u16(0), hi = vdupq_n_u16(0);
	uint32x4_t previous = vdupq_n_u32(0);
	int x = 0;

	for (; x + 16 <= width; x += 16) {
		uint8x16_t bytes = vld1q_u8(p + x);
		previous = vpadalq_u16(previous, vaddq_u16(lo, hi));
		lo = vaddw_u8(lo, vget_low_u8(bytes));
		hi = vaddw_u8(hi, vget_high_u8(bytes));
	}
	uint16x8_t cols = vaddq_u16(lo, hi);
	uint32x4_t weighted = vshlq_n_u32(previous, 4);
	weighted = vmlal_u16(weighted, vget_low_u16(cols), vget_low_u16(weight));
	weighted = vmlal_u16(weighted, vget_high_u16(cols), vget_high_u16(weight));
	weighted = vaddq_u32(weighted, vshlq_n_u32(vpaddlq_u16(lo), 3));
	b += x * a + sum4(weighted);
	a += sum4(vpaddlq_u16(cols));
	for (; x < width; x++) {
		a += p[x];
		b += a;
	}
	return (b % 65521u) << 16 | (a % 65521u);
}

struct yuv_matrix {
	int scale, bias, rv, gu, gv, bu, red_high;
};

struct rgb_terms {
	int upper, green, lower;
};

static inline struct yuv_matrix matrix_for(int hd, int full, int red_high)
{
	return (struct yuv_matrix) {
		.scale = full ? 256 : 298, .bias = 128 - (full ? 0 : 16 * 298),
		.rv = full ? (hd ? 403 : 359) : (hd ? 459 : 409),
		.gu = full ? (hd ? 48 : 88) : (hd ? 55 : 100),
		.gv = full ? (hd ? 120 : 183) : (hd ? 136 : 208),
		.bu = full ? (hd ? 475 : 454) : (hd ? 541 : 516),
		.red_high = red_high,
	};
}

static inline struct rgb_terms chroma(struct yuv_matrix m, int u, int v)
{
	u -= 128;
	v -= 128;
	int red = m.bias + m.rv * v, blue = m.bias + m.bu * u;
	return (struct rgb_terms) {
		m.red_high ? red : blue, m.bias - m.gu * u - m.gv * v, m.red_high ? blue : red
	};
}

// The bias includes 128 for rounding. Discarding the low color bits before
// saturating to 5 or 6 bits gives exactly the result of clipping to 8 first.
static inline uint16_t rgb565(int luma, struct rgb_terms c)
{
	unsigned int upper = __builtin_arm_usat((luma + c.upper) >> 11, 5);
	unsigned int green = __builtin_arm_usat((luma + c.green) >> 10, 6);
	unsigned int lower = __builtin_arm_usat((luma + c.lower) >> 11, 5);
	return (upper << 11) | (green << 5) | lower;
}

// At native resolution one chroma sample supplies a complete 2x2 block.
static inline void draw_pair(uint16_t *d0, uint16_t *d1, const uint8_t *y0,
                             const uint8_t *y1, const uint8_t *u, const uint8_t *v,
                             int width, struct yuv_matrix m)
{
	for (int x = 0; x < width; x += 2) {
		struct rgb_terms c = chroma(m, u[x / 2], v[x / 2]);
		d0[x] = rgb565(m.scale * y0[x], c);
		d0[x + 1] = rgb565(m.scale * y0[x + 1], c);
		d1[x] = rgb565(m.scale * y1[x], c);
		d1[x + 1] = rgb565(m.scale * y1[x + 1], c);
	}
}

#endif
