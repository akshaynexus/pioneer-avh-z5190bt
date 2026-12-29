/* Read-only Task-31 RTC/date-time adapter for the Pioneer CVJ2791-G 8.11
 * controller image (AVH file offset + 0x200fe600 = XIP VMA).
 *
 * Reads the stock STSMNG unpacked-BCD clock snapshot via stock_datetime_get()
 * (AVH 0x285064 / XIP 0x20383664) without writing any RTC, STSMNG, display,
 * flash, or peripheral registers.
 *
 * Constraints:
 * - Call only from UI task 31 on its stock stack (outside avh_call()), never
 *   from graphics task 30, interrupts, or while a touch contact is held.
 * - Zero-initialized struct avh_clock_state requires no explicit init call.
 * - Returns local minutes since 1970-01-01 00:00 (matching state/src/clock.rs,
 *   1..=68374079 for 1970-01-01 00:01 through 2099-12-31 23:59), or 0 when
 *   unset, invalid, torn, or stale (>90000 ms without a minute change).
 *
 * Required controller.ld definition:
 *   stock_datetime_get = 0x20383664;
 */
#ifndef AVH811_CLOCK_H
#define AVH811_CLOCK_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

_Static_assert(sizeof(uintptr_t) == 4, "ARM32 only");

extern void stock_datetime_get(uint8_t year[4], uint8_t month[2], uint8_t *wday,
                               uint8_t day[2], uint8_t hour[2], uint8_t min[2]);

/* Read-only STSMNG double-buffer selector byte in CVJ2791-G 8.11 RAM. */
#define AVH_CLOCK_STS_SEL 0xa0415160u

enum {
    AVH_CLOCK_POLL_MS = 1000,
    AVH_CLOCK_STALE_MS = 90000,
    AVH_CLOCK_RETRIES = 3,
    AVH_CLOCK_YEAR_MIN = 1970,
    AVH_CLOCK_YEAR_MAX = 2099,
    AVH_CLOCK_MINUTES_MAX = 68374079 /* 2099-12-31 23:59 */
};

/* Zero-initialized persistent state owned by Task 31. */
struct avh_clock_state {
    uint32_t last_minutes;
    uint32_t last_change_ms;
    uint8_t has_sample;
    uint8_t stale;
    uint8_t reserved[2];
};

static inline uint8_t avh_clock_rd8(uintptr_t addr) {
    return *(volatile const uint8_t *)addr;
}

static inline uint32_t avh_clock_days_in_month(uint32_t year, uint32_t month) {
    if (month == 2u) {
        if ((year % 4u == 0u) && ((year % 100u != 0u) || (year % 400u == 0u)))
            return 29u;
        return 28u;
    }
    if (month == 4u || month == 6u || month == 9u || month == 11u)
        return 30u;
    if (month >= 1u && month <= 12u)
        return 31u;
    return 0u;
}

/* Validate unpacked decimal digits (rejecting 0x0f unset sentinels and any
 * byte > 9) and Gregorian calendar bounds, converting to local minutes since
 * 1970-01-01 00:00. Returns 0 if unset or invalid. */
static inline uint32_t avh_clock_decode_minutes(const uint8_t yr[4], const uint8_t mo[2],
                                                const uint8_t dy[2], const uint8_t hr[2],
                                                const uint8_t mn[2]) {
    for (unsigned i = 0; i < 4u; ++i) {
        if (yr[i] > 9u)
            return 0u;
    }
    for (unsigned i = 0; i < 2u; ++i) {
        if (mo[i] > 9u || dy[i] > 9u || hr[i] > 9u || mn[i] > 9u)
            return 0u;
    }
    uint32_t year = (uint32_t)yr[0] * 1000u + (uint32_t)yr[1] * 100u +
                    (uint32_t)yr[2] * 10u + (uint32_t)yr[3];
    uint32_t month = (uint32_t)mo[0] * 10u + (uint32_t)mo[1];
    uint32_t day = (uint32_t)dy[0] * 10u + (uint32_t)dy[1];
    uint32_t hour = (uint32_t)hr[0] * 10u + (uint32_t)hr[1];
    uint32_t minute = (uint32_t)mn[0] * 10u + (uint32_t)mn[1];

    if (year < (uint32_t)AVH_CLOCK_YEAR_MIN || year > (uint32_t)AVH_CLOCK_YEAR_MAX)
        return 0u;
    uint32_t dim = avh_clock_days_in_month(year, month);
    if (dim == 0u || day < 1u || day > dim || hour > 23u || minute > 59u)
        return 0u;

    uint32_t days = 0u;
    for (uint32_t y = (uint32_t)AVH_CLOCK_YEAR_MIN; y < year; ++y)
        days += 337u + avh_clock_days_in_month(y, 2u);
    for (uint32_t m = 1u; m < month; ++m)
        days += avh_clock_days_in_month(year, m);
    days += day - 1u;

    uint32_t total = days * 1440u + hour * 60u + minute;
    if (total == 0u || total > (uint32_t)AVH_CLOCK_MINUTES_MAX)
        return 0u;
    return total;
}

/* Read stock_datetime_get() consistently with STSMNG double-buffer selector
 * checks before and after, retrying up to AVH_CLOCK_RETRIES times on a
 * mid-read flip. Returns 0 if torn, unset, or invalid. */
static inline uint32_t avh_clock_sample_minutes(void) {
    uint8_t yr[4], mo[2], dy[2], hr[2], mn[2], wday = 0;
    for (unsigned attempt = 0; attempt < (unsigned)AVH_CLOCK_RETRIES; ++attempt) {
        uint8_t sel_before = avh_clock_rd8(AVH_CLOCK_STS_SEL);
        __asm__ volatile("" ::: "memory");
        stock_datetime_get(yr, mo, &wday, dy, hr, mn);
        __asm__ volatile("" ::: "memory");
        uint8_t sel_after = avh_clock_rd8(AVH_CLOCK_STS_SEL);
        if (sel_before == sel_after)
            return avh_clock_decode_minutes(yr, mo, dy, hr, mn);
    }
    return 0u;
}

/* Sample stock RTC on Task 31's stock stack and enforce staleness (>90 s with
 * no minute change, wrap-safe across uint32_t rollover). Once latched stale,
 * stays invalid until a real minute change occurs. Transient invalid/torn
 * reads return 0 without resetting the frozen-time anchor or reviving stale
 * timestamps. */
static inline uint32_t avh_clock_read(struct avh_clock_state *state, uint32_t now_ms) {
    if (!state)
        return 0u;
    uint32_t minutes = avh_clock_sample_minutes();
    if (minutes == 0u) {
        if (state->has_sample && !state->stale &&
            (uint32_t)(now_ms - state->last_change_ms) > (uint32_t)AVH_CLOCK_STALE_MS)
            state->stale = 1u;
        return 0u;
    }
    if (!state->has_sample || minutes != state->last_minutes) {
        state->last_minutes = minutes;
        state->last_change_ms = now_ms;
        state->has_sample = 1u;
        state->stale = 0u;
        return minutes;
    }
    if (state->stale)
        return 0u;
    if ((uint32_t)(now_ms - state->last_change_ms) > (uint32_t)AVH_CLOCK_STALE_MS) {
        state->stale = 1u;
        return 0u;
    }
    return minutes;
}

#ifdef __cplusplus
}
#endif
#endif
