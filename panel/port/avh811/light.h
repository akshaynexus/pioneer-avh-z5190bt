/* Bounded brightness adapter for the Pioneer CVJ2791-G 8.11 controller.
 *
 * Bridges Material Home's brightness request and illumination/readback hooks
 * to the existing stock UI picture-adjustment and status-manager routines.
 *
 * Constraints:
 * - Call only from UI task 31 (avh_drain), never from graphics task 30
 *   (avh_present), interrupts, or inside avh_call.
 * - Never writes PWM, GPIO, LCD clock, flash, NVRAM, or thermal caps directly.
 * - All brightness changes go through stock_picture_adjust(4, step, 2), which
 *   validates 1..48, maps via the stock 4..100 curve, enforces the active
 *   thermal zone cap, and ramps the sub-MCU via the stock 20 ms timer task.
 * - Refresh rate readback is unavailable in 8.11; pass 0 for refresh_millihz.
 *
 * Required controller.ld definitions (AVH file offset + 0x200fe600):
 *   stock_picture_adjust = 0x2031823c;
 *   stock_backlight_duty = 0x20383444;
 *   stock_dimmer_mode    = 0x2037266c;
 */
#ifndef AVH811_LIGHT_H
#define AVH811_LIGHT_H

#include <stdint.h>
#include "../material_home.h"

#ifdef __cplusplus
extern "C" {
#endif

extern uint32_t stock_picture_adjust(uint32_t kind, int32_t value, uint32_t condition);
extern uint32_t stock_backlight_duty(void);
extern uint32_t stock_dimmer_mode(void);
extern uint32_t stock_dimmer_persist_ok(void);
extern uint32_t stock_dimmer_profile(void);
extern void stock_dimmer_persist(uint32_t profile, uint32_t field, int32_t step);

#define AVH_LIGHT_UNKNOWN 0xffffffffu
/* Read-only stock state addresses in CVJ2791-G 8.11 RAM. */
#define AVH_LIGHT_CTX_BASE 0xa01c3950u
#define AVH_LIGHT_PIC_BOOT_DONE 0xa0519654u /* uint8_t: 1 after UI first apply */
#define AVH_LIGHT_PIC_LAST_STEP 0xa0d86c16u /* uint8_t: stock bank step 1..48 */

enum {
    AVH_LIGHT_KIND_DIMMER = 4,
    AVH_LIGHT_COND_RUNTIME = 2,
    AVH_LIGHT_STEP_MIN = 1,
    AVH_LIGHT_STEP_MAX = 48,
    AVH_LIGHT_DUTY_MIN = 4,
    AVH_LIGHT_DUTY_MAX = 100,
    AVH_LIGHT_THERMAL_ZONES = 8,

    AVH_LIGHT_CTX_KIND = 0x00,        /* uint8_t: 0 idle, 1 thermal, 2 user */
    AVH_LIGHT_CTX_CLAMPED = 0x02,     /* int16_t: clamped target duty 0..100 */
    AVH_LIGHT_CTX_RAMP_TIMER = 0x0a,  /* int16_t: 20 ms timer handle, -1 idle */
    AVH_LIGHT_CTX_WATCH_TIMER = 0x0c, /* int16_t: 1000 ms thermal timer, >=0 ready */
    AVH_LIGHT_CTX_USER_DUTY = 0x0e,   /* int16_t: unclamped UI target duty */
    AVH_LIGHT_CTX_ZONE = 0x18,        /* uint8_t: thermal zone index 0..7 */
    AVH_LIGHT_CTX_BOOT_DONE = 0x19,   /* uint8_t: 1 after boot dimmer init */
    AVH_LIGHT_CTX_CAPS = 0xc8         /* 8 x {int16_t cap, int16_t ramp} */
};

/* Only the explicit Day/Night release action reaches this path. Runtime
 * brightness (including Sunlight) never implies a persistent change.
 * 0x205d9268 passes profile, field and a sign-extended step in r0..r2.
 * The stock jump table accepts 0..13, including Disc profile 0. */
static inline uint32_t avh_dimmer_persist(uint32_t night, int32_t step) {
    if (night > 1 || stock_dimmer_persist_ok() != 1) return 0;
    uint32_t profile = stock_dimmer_profile();
    if (profile > 13) return 0;
    if (step < AVH_LIGHT_STEP_MIN) step = AVH_LIGHT_STEP_MIN;
    if (step > AVH_LIGHT_STEP_MAX) step = AVH_LIGHT_STEP_MAX;
    stock_dimmer_persist(profile, 6 + night, step);
    return 1;
}

enum avh_light_result {
    AVH_LIGHT_OK = 0,
    AVH_LIGHT_UNCHANGED = 1,
    AVH_LIGHT_NOT_READY = -1,
    AVH_LIGHT_INVALID = -2,
    AVH_LIGHT_REJECTED = -3
};

struct avh_light_state {
    uint8_t applied_step;
    uint8_t applied_duty;
    uint8_t last_lights;
    uint8_t active;
    uint32_t reported_backlight, reported_limit;
};

static inline uint8_t avh_light_rd8(uintptr_t addr) {
    return *(volatile const uint8_t *)addr;
}

static inline int16_t avh_light_rd16s(uintptr_t addr) {
    return *(volatile const int16_t *)addr;
}

static inline uint8_t avh_light_duty_for_step(uint32_t step) {
    static const uint8_t curve[48] = {
         4,  5,  6,  7,  8,  9, 10, 12, 14, 16, 18, 20,
        22, 24, 26, 28, 30, 32, 34, 36, 38, 40, 42, 44,
        46, 48, 50, 52, 54, 56, 58, 60, 62, 64, 66, 68,
        70, 72, 74, 76, 78, 80, 84, 86, 88, 92, 96, 100
    };
    if (step < AVH_LIGHT_STEP_MIN || step > AVH_LIGHT_STEP_MAX)
        return 0;
    return curve[step - 1u];
}

/* Maps a bounded 4..100 duty request to the highest stock step 1..48 that
 * does not exceed the request (exact inverse for all 48 stock curve values).
 * Rejects values below the curve minimum (0..3, including 0 / Display Off)
 * or above 100 by returning 0. */
static inline uint8_t avh_light_step_for_duty(uint32_t duty) {
    if (duty < AVH_LIGHT_DUTY_MIN || duty > AVH_LIGHT_DUTY_MAX)
        return 0;
    uint8_t best = AVH_LIGHT_STEP_MIN;
    for (uint32_t step = AVH_LIGHT_STEP_MIN; step <= AVH_LIGHT_STEP_MAX; ++step) {
        if (avh_light_duty_for_step(step) <= duty)
            best = (uint8_t)step;
        else
            break;
    }
    return best;
}

static inline void avh_light_reset(struct avh_light_state *st) {
    if (!st)
        return;
    st->applied_step = 0;
    st->applied_duty = 0;
    st->last_lights = MATERIAL_UNKNOWN;
    st->active = 0;
    st->reported_backlight = AVH_LIGHT_UNKNOWN;
    st->reported_limit = 0;
}

/* Take a single read-only snapshot of stock dimmer readiness, thermal zone,
 * and active thermal cap. The sampled zone index is bounds-checked once
 * before indexing the 8-entry cap table. */
struct avh_light_cap {
    int16_t watch;
    uint8_t zone, duty;
};

static inline int avh_light_sample_cap(struct avh_light_cap *out) {
    if (avh_light_rd8(AVH_LIGHT_PIC_BOOT_DONE) != 1u)
        return 0;
    if (avh_light_rd8(AVH_LIGHT_CTX_BASE + AVH_LIGHT_CTX_BOOT_DONE) != 1u)
        return 0;
    int16_t watch = avh_light_rd16s(AVH_LIGHT_CTX_BASE + AVH_LIGHT_CTX_WATCH_TIMER);
    if (watch < 0)
        return 0;
    uint8_t zone = avh_light_rd8(AVH_LIGHT_CTX_BASE + AVH_LIGHT_CTX_ZONE);
    if (zone >= AVH_LIGHT_THERMAL_ZONES)
        return 0;
    int16_t cap = avh_light_rd16s(AVH_LIGHT_CTX_BASE + AVH_LIGHT_CTX_CAPS +
                                  (uintptr_t)zone * 4u);
    if (cap < 1 || cap > (int16_t)AVH_LIGHT_DUTY_MAX)
        return 0;
    if (out) {
        out->watch = watch;
        out->zone = zone;
        out->duty = (uint8_t)cap;
    }
    return 1;
}

static inline int avh_light_ready(void) {
    return avh_light_sample_cap(0);
}

static inline uint32_t avh_light_thermal_cap(void) {
    struct avh_light_cap cap;
    return avh_light_sample_cap(&cap) ? cap.duty : AVH_LIGHT_UNKNOWN;
}

/* Readback of stock STSMNG dimmer mode: MATERIAL_DAY (1) or MATERIAL_NIGHT (2). */
static inline uint32_t avh_light_illumination(void) {
    if (!avh_light_ready())
        return MATERIAL_UNKNOWN;
    uint32_t mode = stock_dimmer_mode();
    if (mode == MATERIAL_DAY || mode == MATERIAL_NIGHT)
        return mode;
    return MATERIAL_UNKNOWN;
}

/* Only a settled stock clamp can explain a limit. Never infer one from
 * the Material slider, a running ramp or a difference in readback. */
static inline int16_t avh_light_limited_request(uint8_t cap) {
    int16_t user = avh_light_rd16s(AVH_LIGHT_CTX_BASE + AVH_LIGHT_CTX_USER_DUTY);
    if (user < AVH_LIGHT_DUTY_MIN || user > AVH_LIGHT_DUTY_MAX || user <= cap ||
        avh_light_rd16s(AVH_LIGHT_CTX_BASE + AVH_LIGHT_CTX_CLAMPED) != cap ||
        avh_light_rd8(AVH_LIGHT_CTX_BASE + AVH_LIGHT_CTX_KIND) != 0 ||
        avh_light_rd16s(AVH_LIGHT_CTX_BASE + AVH_LIGHT_CTX_RAMP_TIMER) != -1)
        return 0;
    return user;
}

/* Bracket the one ordinary duty read with matching stock samples. A torn
 * sample suppresses the limit without discarding a valid duty (including 0). */
static inline uint32_t avh_light_report(uint32_t *limit) {
    struct avh_light_cap before, after;
    *limit = 0;
    if (!avh_light_sample_cap(&before))
        return AVH_LIGHT_UNKNOWN;
    int16_t user = avh_light_limited_request(before.duty);
    uint32_t duty = stock_backlight_duty();
    if (user && duty == before.duty && avh_light_sample_cap(&after) &&
        after.zone == before.zone && after.watch == before.watch && after.duty == duty &&
        avh_light_limited_request(after.duty) == user)
        *limit = duty;
    return duty <= AVH_LIGHT_DUTY_MAX ? duty : AVH_LIGHT_UNKNOWN;
}

static inline uint32_t avh_light_readback(void) {
    uint32_t limit;
    return avh_light_report(&limit);
}

/* Last applied stock bank, populated by 0x20462858..0x20462964.
 * The fifth signed byte is temperature (kind 5), not the dimmer step. */
static inline void avh_picture_values(int8_t out[5]) {
    for (unsigned i = 0; i < 5; ++i)
        out[i] = (int8_t)avh_light_rd8(0xa0d86c0fu + i);
}

static inline uint32_t avh_picture_once(uint32_t kind, int32_t value) {
    if (kind > 5 || !avh_light_ready()) return 0;
    int32_t bound = kind == 5 ? 3 : 24;
    if (kind == AVH_LIGHT_KIND_DIMMER ? (value < 1 || value > 48) :
        (value < -bound || value > bound))
        return 0;
    return stock_picture_adjust(kind, value, AVH_LIGHT_COND_RUNTIME);
}

/* Apply a bounded stock dimmer step (1..48) through stock_picture_adjust.
 * Thermal caps are always enforced inside the stock service. */
static inline int32_t avh_light_apply_step(struct avh_light_state *st, uint32_t step) {
    if (!st || step < AVH_LIGHT_STEP_MIN || step > AVH_LIGHT_STEP_MAX)
        return AVH_LIGHT_INVALID;
    if (!avh_light_ready())
        return AVH_LIGHT_NOT_READY;
    uint8_t duty = avh_light_duty_for_step(step);
    int16_t cur_user = avh_light_rd16s(AVH_LIGHT_CTX_BASE + AVH_LIGHT_CTX_USER_DUTY);
    if (st->active && st->applied_step == (uint8_t)step && cur_user == (int16_t)duty)
        return AVH_LIGHT_UNCHANGED;
    if (stock_picture_adjust(AVH_LIGHT_KIND_DIMMER, (int32_t)step,
                             AVH_LIGHT_COND_RUNTIME) != 1u)
        return AVH_LIGHT_REJECTED;
    st->applied_step = (uint8_t)step;
    st->applied_duty = duty;
    st->active = 1u;
    return AVH_LIGHT_OK;
}

/* Apply an explicit Material Home brightness request (4..100). */
static inline int32_t avh_light_apply_duty(struct avh_light_state *st, uint32_t duty) {
    if (!st)
        return AVH_LIGHT_INVALID;
    uint8_t step = avh_light_step_for_duty(duty);
    if (!step)
        return AVH_LIGHT_INVALID;
    return avh_light_apply_step(st, step);
}

/* Alias for applying an explicit UI duty request; fast-paths when the
 * requested step and stock's unclamped target already match. */
static inline int32_t avh_light_sync(struct avh_light_state *st, uint32_t desired_duty) {
    return avh_light_apply_duty(st, desired_duty);
}

/* Call only when retiring back to stock Pioneer Home (while owner() != 0,
 * never during Display Off, Rear Camera, or Service Mode). Restores stock's
 * cached bank dimmer step without writing NVRAM. */
static inline int32_t avh_light_restore_stock(struct avh_light_state *st) {
    if (!st)
        return AVH_LIGHT_INVALID;
    int was_active = st->active != 0u;
    st->active = 0u;
    st->applied_step = 0u;
    st->applied_duty = 0u;
    if (!was_active)
        return AVH_LIGHT_UNCHANGED;
    if (!avh_light_ready())
        return AVH_LIGHT_NOT_READY;
    uint8_t stock_step = avh_light_rd8(AVH_LIGHT_PIC_LAST_STEP);
    if (stock_step < AVH_LIGHT_STEP_MIN || stock_step > AVH_LIGHT_STEP_MAX)
        return AVH_LIGHT_NOT_READY;
    uint8_t stock_duty = avh_light_duty_for_step(stock_step);
    int16_t cur_user = avh_light_rd16s(AVH_LIGHT_CTX_BASE + AVH_LIGHT_CTX_USER_DUTY);
    if (cur_user == (int16_t)stock_duty)
        return AVH_LIGHT_UNCHANGED;
    if (stock_picture_adjust(AVH_LIGHT_KIND_DIMMER, (int32_t)stock_step,
                             AVH_LIGHT_COND_RUNTIME) != 1u)
        return AVH_LIGHT_REJECTED;
    return AVH_LIGHT_OK;
}

#ifdef __cplusplus
}
#endif
#endif
