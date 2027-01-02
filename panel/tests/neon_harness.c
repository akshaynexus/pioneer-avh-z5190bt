/* Run the controller's pixel loops under user-mode ARM emulation.
 *
 * Without arguments the NEON loops stay off. With any argument, first compare
 * them with the portable loops on random input, then turn them on. Both runs
 * drive the same screens and print a checksum of every frame, so the two
 * outputs must be identical. tools/neon-check.sh compares them.
 *
 * material_native_simd() needs a privileged mode and the stock kernel. The
 * firmware checks cover it. This caller sets avh_neon_on itself. */
#include "../port/material_home.h"
#include "../port/avh811/bridge.h"

extern int32_t material_native_start(uint8_t *, size_t, uint32_t);
extern int32_t material_native_anim(uint32_t, uint32_t);
extern uint8_t *material_native_pixels(uint32_t, uint32_t);
extern int32_t material_native_dirty(uint32_t, uint32_t, uint16_t *);

extern void avh_neon_span(uint32_t *, uint32_t, const int32_t *);
extern void avh_neon_lerp(uint32_t *, const uint16_t *, const uint16_t *, uint32_t, uint32_t);
extern void avh_neon_blend(uint32_t *, uint32_t, uint32_t, uint32_t);
extern void avh_scalar_span(uint32_t *, uint32_t, const int32_t *);
extern void avh_scalar_lerp(uint32_t *, const uint16_t *, const uint16_t *, uint32_t, uint32_t);
extern void avh_scalar_blend(uint32_t *, uint32_t, uint32_t, uint32_t);
extern uint8_t avh_neon_on;

enum { ARENA = 0x1c0000, STACK = 48 * 1024, PIXELS = 840 * 480 };
static _Alignas(16) uint8_t arena[ARENA];
__attribute__((used)) static _Alignas(16) uint8_t private_stack[STACK];
static uint8_t cover[MATERIAL_COVER_BYTES];
static struct material_now now;
static struct material_info in;
static uint32_t at = 100;

static int call(uint32_t n, uint32_t a0, uint32_t a1, uint32_t a2) {
    register uint32_t a __asm__("r0") = a0, b __asm__("r1") = a1;
    register uint32_t c __asm__("r2") = a2, d __asm__("r7") = n;
    __asm__ volatile("svc 0" : "+r"(a) : "r"(b), "r"(c), "r"(d) : "memory");
    return (int)a;
}
__attribute__((noreturn)) static void quit(uint32_t code) {
    call(1, code, 0, 0);
    for (;;)
        ;
}
void material_board_fault(uint32_t reason) { quit(200u + (reason & 31u)); }

static void number(char **p, uint32_t v) {
    char digits[10];
    unsigned n = 0;
    do
        digits[n++] = (char)('0' + v % 10u);
    while ((v /= 10u) != 0);
    while (n)
        *(*p)++ = digits[--n];
    *(*p)++ = ' ';
}

static uint32_t focus(void) {
    material_status(&in, sizeof in);
    return in.focus;
}

/* A marker for instruction counters. The kernel rejects it. */
static void mark(uint32_t step, int32_t result) { call(888, step, (uint32_t)result, 0); }

/* Print the step, its result, a frame checksum and the pixels to copy. */
static void report(uint32_t step, int32_t result) {
    uint16_t dirty[12] = {0};
    uint32_t sum = 2166136261u, area = 0, id = focus();
    if (result < 0)
        quit(4);
    const uint32_t *px = (const uint32_t *)material_native_pixels(id, in.frame);
    if (!px || material_native_dirty(id, in.frame, dirty))
        quit(5);
    for (unsigned i = 0; i < PIXELS; ++i)
        sum = (sum ^ px[i]) * 16777619u;
    for (unsigned i = 0; i < 12; i += 4)
        if (dirty[i] < dirty[i + 2])
            area += (uint32_t)(dirty[i + 2] - dirty[i]) * (uint32_t)(dirty[i + 3] - dirty[i + 1]);
    char line[64], *p = line;
    number(&p, step);
    number(&p, (uint32_t)result);
    number(&p, sum);
    number(&p, area);
    p[-1] = '\n';
    call(4, 1, (uint32_t)line, (uint32_t)(p - line));
}

#define STEP(id, expr)                                                                             \
    do {                                                                                           \
        uint32_t f = focus();                                                                      \
        mark(0, 0);                                                                                \
        int32_t rc = (expr);                                                                       \
        mark(id, rc);                                                                              \
        (void)f;                                                                                   \
        report(id, rc);                                                                            \
    } while (0)

static uint32_t seed = 1;
static uint32_t noise(void) {
    seed = seed * 1664525u + 1013904223u;
    return seed ^ (seed >> 16);
}

/* d8-d15 belong to the caller. Keep known values there around a call. */
static uint32_t kept[16], seen[16];
#define GUARDED(expr)                                                                              \
    do {                                                                                           \
        __asm__ volatile(".fpu neon\n\tvldmia %0, {d8-d15}" : : "r"(kept) : "memory");             \
        (expr);                                                                                    \
        __asm__ volatile(".fpu neon\n\tvstmia %0, {d8-d15}" : : "r"(seen) : "memory");             \
        for (unsigned i = 0; i < 16; ++i)                                                          \
            if (seen[i] != kept[i])                                                                \
                quit(10);                                                                          \
    } while (0)

static uint32_t got[304], want[304];
static uint16_t rows[2][296 * 4 + 1];

static void reset(void) {
    for (unsigned i = 0; i < 304; ++i)
        got[i] = want[i] = noise();
}
static void compare(uint32_t code) {
    for (unsigned i = 0; i < 304; ++i)
        if (got[i] != want[i])
            quit(code);
}

static void kernels(void) {
    for (unsigned i = 0; i < 16; ++i)
        kept[i] = noise();
    for (unsigned round = 0; round < 1500; ++round) {
        uint32_t n = 8u * (1u + noise() % 36u);
        /* Rows start at any word, as they do inside the canvas. */
        uint32_t skip = noise() % 8u;
        int32_t c[6];
        for (unsigned i = 0; i < 3; ++i) {
            int32_t a = (int32_t)(noise() & 255u) << 16, b = (int32_t)(noise() & 255u) << 16;
            c[i] = a + 32768;
            c[i + 3] = (b - a) / (int32_t)n;
        }
        reset();
        avh_scalar_span(want + skip, n, c);
        GUARDED(avh_neon_span(got + skip, n, c));
        compare(11);

        uint32_t f = noise() % 256u;
        for (unsigned i = 0; i < 2; ++i)
            for (unsigned k = 0; k < 296 * 4; ++k)
                rows[i][k] = round & 1u ? (uint16_t)(noise() % 65281u) : (noise() & 1u ? 65280 : 0);
        reset();
        avh_scalar_lerp(want + skip, rows[0] + 4, rows[1] + 4, n, f);
        GUARDED(avh_neon_lerp(got + skip, rows[0] + 4, rows[1] + 4, n, f));
        compare(12);
    }
    /* Every opacity and every channel value, hence every rounding case. */
    for (uint32_t a = 0; a < 256; ++a)
        for (unsigned round = 0; round < 8; ++round) {
            static const uint8_t ink[8] = {0, 1, 63, 127, 128, 200, 254, 255};
            uint32_t rgb = ink[round] | (noise() & 255u) << 8 | (255u - ink[round]) << 16;
            for (unsigned i = 0; i < 256; ++i)
                got[i] = want[i] = i | (255u - i) << 8 | (i ^ 85u) << 16 | noise() << 24;
            avh_scalar_blend(want, 256, rgb, a);
            GUARDED(avh_neon_blend(got, 256, rgb, a));
            compare(13);
        }
}

/* The steps are base: down, +1: up, +2: animation frames, +3: settled. */
static void tap(uint32_t step, uint32_t x, uint32_t y, unsigned frames) {
    STEP(step, material_event(f, MATERIAL_DOWN, x, y, at));
    at += 33;
    STEP(step + 1, material_event(f, MATERIAL_UP, x, y, at));
    for (unsigned i = 1; i <= frames; ++i)
        STEP(step + 2, material_native_anim(f, at + i * 50u / 3u));
    at += 450;
    STEP(step + 3, material_native_anim(f, at));
}

static int find_player(void) {
    for (uint32_t y = 120; y < 470; y += 60)
        for (uint32_t x = 140; x < 800; x += 100) {
            material_event(focus(), MATERIAL_HOME, 0, 0, at);
            material_event(focus(), MATERIAL_DOWN, x, y, at);
            at += 33;
            material_event(focus(), MATERIAL_UP, x, y, at);
            at += 450;
            material_native_anim(focus(), at);
            focus();
            if (in.page == MATERIAL_PAGE_PLAYER && in.source == 2)
                return 1;
        }
    return 0;
}

__attribute__((used)) static void run(uint32_t neon) {
    if (neon) {
        kernels();
        avh_neon_on = 1;
    }
    if (material_native_start(arena, ARENA, 29974208))
        quit(2);
    STEP(1, material_resume());
    STEP(2, material_native_anim(f, 0));
    tap(10, 58, 144, 15); /* Equalizer, with a vertical page slide */
    uint32_t s = at;
    STEP(20, material_event(f, MATERIAL_DOWN, 398, 141, s));
    STEP(21, material_event(f, MATERIAL_MOVE, 398, 120, s + 125));
    STEP(22, material_event(f, MATERIAL_MOVE, 398, 160, s + 250));
    STEP(23, material_event(f, MATERIAL_UP, 398, 160, s + 300));
    at += 700;
    STEP(24, material_native_anim(f, at));
    tap(30, 58, 432, 15);  /* Settings */
    tap(34, 284, 104, 15); /* A category, with a horizontal slide */
    STEP(40, material_event(f, MATERIAL_HOME, 0, 0, at));
    at += 450;
    STEP(41, material_native_anim(f, at));
    STEP(42, material_native_volume(f, 12, 1, 1));
    STEP(43, material_native_volume(f, 13, 1, 1));
    STEP(44, material_native_volume(f, 13, 1, 0));
    if (!find_player())
        quit(3);
    now = (struct material_now){.session = in.session, .source = in.source, .item = 1, .state = 2,
                                .caps = 1 | 2 | 8 | 16, .position_ms = 72000, .duration_ms = 175000};
    for (unsigned i = 0; i < 16; ++i)
        now.title[i] = "Cover transition"[i];
    STEP(50, material_playback(f, &now, sizeof now));
    now.position_ms += 1000;
    STEP(51, material_playback(f, &now, sizeof now));
    for (unsigned i = 0; i < sizeof cover; ++i)
        cover[i] = (uint8_t)(i * 37u + (i >> 6) * 11u);
    STEP(52, material_cover(f, now.session, 1, cover, sizeof cover));
    for (unsigned i = 0; i <= 20; ++i)
        STEP(53, material_native_anim(f, at + i * 50u / 3u));
    for (unsigned i = 0; i < 4; ++i) {
        now.position_ms += 1000;
        STEP(54, material_playback(f, &now, sizeof now));
    }
    STEP(55, material_native_volume(f, 14, 1, 1));
    STEP(56, material_native_volume(f, 15, 1, 1));
    STEP(57, material_native_volume(f, 15, 1, 0));
    at += 1000;
    tap(60, 620, 358, 12); /* Pause, with a ripple */
    quit(0);
}

__attribute__((naked, noreturn)) void _start(void) {
    __asm__ volatile("ldr r0, [sp]\n\tsub r0, r0, #1\n\tldr sp, =private_stack\n\t"
                     "add sp, sp, #49152\n\tbl run\n\t.ltorg");
}
