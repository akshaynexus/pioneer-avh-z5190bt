/* Bounded compact-allocator regression harness for the sealed ARM32 object.
 * Exercises material_native_start with the exact 1.75 MiB (0x1c0000) arena and
 * a dedicated 48 KiB private stack with guard word, matching the controller
 * port budget. Only this test caller uses Linux syscalls under qemu-arm. */
#include "../port/material_home.h"
#include "../port/avh811/bridge.h"

_Static_assert(sizeof(uintptr_t) == 4, "ARM32 only");
_Static_assert(sizeof(struct material_info) == 60, "status layout");
_Static_assert(sizeof(struct material_port) == 52, "port layout");
_Static_assert(sizeof(struct material_msg) == 20, "message layout");
_Static_assert(sizeof(struct material_now) == 256, "playback layout");

extern int32_t material_native_cover(uint32_t focus, uint32_t session, uint32_t item,
                                       const uint8_t *slot, size_t len, uint32_t event);
extern int32_t material_native_start(uint8_t *base, size_t bytes, uint32_t minutes);
extern uint8_t *material_native_pixels(uint32_t focus, uint32_t frame);
extern int32_t material_native_anim(uint32_t focus, uint32_t ms);
extern int32_t material_native_sound(uint32_t revision, uint32_t sound_revision,
                                     uint8_t *dest, size_t bytes);
extern int32_t material_native_seed(const uint8_t *src, size_t bytes);
extern int32_t material_native_stage(uint32_t revision, uint32_t sound_revision,
                                     uint8_t *dest, size_t bytes);
extern int32_t material_native_stage_seed(const uint8_t *src, size_t bytes);
struct avh_tone {
    uint8_t boost, loudness, leveler, retriever, valid, editable, intent, reserved;
};
_Static_assert(sizeof(struct avh_tone) == 8, "tone layout");
extern int32_t material_native_tone(uint32_t revision, uint32_t sound_revision,
                                    struct avh_tone *dest, size_t bytes);
extern int32_t material_native_tone_seed(const struct avh_tone *src, size_t bytes);

enum {
    COMPACT_ARENA = 0x1c0000u,
    COMPACT_STACK = 48u * 1024u,
    STACK_GUARD = 0xabc75192u,
    NATIVE_SOUND_BYTES = 24u,
    NATIVE_SEED_BYTES = 21u,
    NATIVE_STAGE_BYTES = 4u
};

static _Alignas(16) uint8_t arena[COMPACT_ARENA];
static __attribute__((used)) _Alignas(16) uint8_t private_stack[COMPACT_STACK];
static struct material_now now_buf;
static uint8_t cover[MATERIAL_COVER_BYTES];

static int syscall3(uint32_t n, uint32_t fd, void *p, uint32_t len) {
    register uint32_t a __asm__("r0") = fd;
    register void *b __asm__("r1") = p;
    register uint32_t c __asm__("r2") = len;
    register uint32_t d __asm__("r7") = n;
    __asm__ volatile("svc 0" : "+r"(a) : "r"(b), "r"(c), "r"(d) : "cc", "memory");
    return (int)a;
}

__attribute__((used, noreturn)) static void quit(uint32_t code) {
    syscall3(1, code, 0, 0);
    __builtin_unreachable();
}

#define REQUIRE(expr)                                                                          \
    do {                                                                                       \
        if (!(expr))                                                                           \
            quit(__LINE__);                                                                    \
    } while (0)

void material_board_fault(uint32_t reason) { quit(246 + reason); }

static void zero_bytes(void *dst, size_t n) {
    volatile uint8_t *p = dst;
    for (size_t i = 0; i < n; ++i)
        p[i] = 0;
}

static void read_exact(void *data, size_t size) {
    uint8_t *p = data;
    while (size) {
        int n = syscall3(3, 0, p, size);
        REQUIRE(n > 0 && (size_t)n <= size);
        p += n;
        size -= (size_t)n;
    }
}

static void write_exact(const void *data, size_t size) {
    const uint8_t *p = data;
    while (size) {
        int n = syscall3(4, 1, (void *)p, size);
        REQUIRE(n > 0 && (size_t)n <= size);
        p += n;
        size -= (size_t)n;
    }
}

struct cmd_pkt {
    uint32_t op;
    uint32_t a, b, c, d, e;
};

struct reply_pkt {
    int32_t rc;
    uint32_t peak;
    uint32_t pixels_ok;
    uint32_t h1, h2;
    struct material_info info;
};

_Static_assert(sizeof(struct cmd_pkt) == 24, "host command layout");
_Static_assert(sizeof(struct reply_pkt) == 80, "host reply layout");

static void verify_and_hash_frame(const uint8_t *px, uint32_t *out_h1, uint32_t *out_h2) {
    const uint32_t *w = (const uint32_t *)px;
    uint32_t h1 = 2166136261u, h2 = 0x9e3779b9u;
    uint32_t bright = 0;
    for (unsigned i = 0; i < MATERIAL_WIDTH * MATERIAL_HEIGHT; ++i) {
        uint32_t v = w[i];
        REQUIRE((v >> 24) == 255u);
        if ((v & 0xffu) > 120u || ((v >> 8) & 0xffu) > 120u || ((v >> 16) & 0xffu) > 120u)
            bright++;
        h1 = (h1 ^ v) * 16777619u;
        h2 = ((h2 << 5) ^ (h2 >> 27) ^ v) * 2246822519u;
    }
    REQUIRE(bright > 200u);
    *out_h1 = h1;
    *out_h2 = h2;
}

__attribute__((used, noinline)) static void exercise(void) {
    REQUIRE(material_abi() == MATERIAL_ABI_V1);
    REQUIRE(material_native_start(arena + 1, COMPACT_ARENA - 1, 0) == MATERIAL_INVALID);
    REQUIRE(material_native_start(arena, COMPACT_ARENA - 16, 0) == MATERIAL_INVALID);
    REQUIRE(material_native_start(arena, COMPACT_ARENA, 0) == 0);
    REQUIRE(material_native_start(arena, COMPACT_ARENA, 0) == MATERIAL_STATE);

    struct reply_pkt rep;
    zero_bytes(&rep, sizeof rep);
    rep.peak = (uint32_t)material_heap_peak();
    rep.pixels_ok = 1;
    REQUIRE(material_status(&rep.info, sizeof rep.info) == 0);
    write_exact(&rep, sizeof rep);

    for (;;) {
        struct cmd_pkt cmd;
        read_exact(&cmd, sizeof cmd);
        if (cmd.op == 0)
            break;

        struct reply_pkt out;
        zero_bytes(&out, sizeof out);
        _Alignas(2) uint8_t snap[NATIVE_SOUND_BYTES];
        switch (cmd.op) {
        case 1:
            out.rc = material_resume();
            break;
        case 2:
            out.rc = material_suspend(cmd.a);
            break;
        case 3:
            out.rc = material_event(cmd.a, cmd.b, (uint16_t)cmd.c, (uint16_t)cmd.d, cmd.e);
            break;
        case 4:
            out.rc = material_clock(cmd.a, cmd.b);
            break;
        case 5:
            out.rc = material_display_report(cmd.a, cmd.b, cmd.c);
            break;
        case 6:
            out.rc = material_projection((uint8_t)cmd.a, (uint8_t)cmd.b, (uint8_t)cmd.c,
                                         (uint8_t)cmd.d);
            break;
        case 7:
            read_exact(&now_buf, sizeof now_buf);
            REQUIRE(material_playback(cmd.a, &now_buf, sizeof(now_buf) - 1) == MATERIAL_INVALID);
            out.rc = material_playback(cmd.a, &now_buf, sizeof now_buf);
            break;
        case 8: {
            uint8_t stage[NATIVE_STAGE_BYTES];
            zero_bytes(snap, sizeof snap);
            zero_bytes(stage, sizeof stage);
            REQUIRE(material_native_sound(cmd.a, cmd.b, snap, sizeof(snap) - 1) ==
                    MATERIAL_INVALID);
            REQUIRE(material_native_stage(cmd.a, cmd.b, stage, sizeof(stage) - 1) ==
                    MATERIAL_INVALID);
            out.rc = material_native_sound(cmd.a, cmd.b, snap, sizeof snap);
            if (out.rc == 0)
                out.rc = material_native_stage(cmd.a, cmd.b, stage, sizeof stage);
            break;
        }
        case 9: {
            uint8_t seed[NATIVE_SEED_BYTES];
            read_exact(seed, sizeof seed);
            REQUIRE(material_native_seed(seed, sizeof(seed) - 1) == MATERIAL_INVALID);
            out.rc = material_native_seed(seed, sizeof seed);
            break;
        }
        case 10: {
            uint8_t stage_seed[NATIVE_STAGE_BYTES];
            read_exact(stage_seed, sizeof stage_seed);
            REQUIRE(material_native_stage_seed(stage_seed, sizeof(stage_seed) - 1) ==
                    MATERIAL_INVALID);
            out.rc = material_native_stage_seed(stage_seed, sizeof stage_seed);
            break;
        }
        case 11: {
            uint8_t key[64];
            REQUIRE(cmd.b <= sizeof key);
            if (cmd.b > 0)
                read_exact(key, cmd.b);
            int16_t val = 99;
            REQUIRE(material_setting(cmd.a - 1, (const char *)key, cmd.b, &val) ==
                        MATERIAL_STALE &&
                    val == 99);
            out.rc = material_setting(cmd.a, (const char *)key, cmd.b, &val);
            out.h1 = (uint32_t)(int32_t)val;
            break;
        }
        case 12:
        case 13: {
            uint8_t *px = material_native_pixels(cmd.a, cmd.b);
            if (px == arena) {
                verify_and_hash_frame(px, &out.h1, &out.h2);
                out.rc = 0;
            } else {
                out.rc = MATERIAL_STATE;
            }
            break;
        }
        case 14: {
            struct avh_tone seed = {.valid = 15, .editable = 15};
            REQUIRE(material_native_tone_seed(&seed, sizeof seed - 1) == MATERIAL_INVALID);
            out.rc = material_native_tone_seed(&seed, sizeof seed);
            break;
        }
        case 15: {
            struct avh_tone tone = {.reserved = 99};
            REQUIRE(material_native_tone(cmd.a, cmd.b, &tone, sizeof tone - 1) == MATERIAL_INVALID);
            REQUIRE(material_native_tone(cmd.a, cmd.b + 1, &tone, sizeof tone) == MATERIAL_STALE);
            REQUIRE(tone.reserved == 99);
            out.rc = material_native_tone(cmd.a, cmd.b, &tone, sizeof tone);
            out.h1 = tone.boost | (uint32_t)tone.loudness << 8 | (uint32_t)tone.leveler << 16 |
                     (uint32_t)tone.retriever << 24;
            out.h2 = tone.valid | (uint32_t)tone.editable << 8 | (uint32_t)tone.intent << 16 |
                     (uint32_t)tone.reserved << 24;
            break;
        }
        case 16:
            out.rc = material_native_anim(cmd.a, cmd.b);
            break;
        case 17:
            read_exact(cover, sizeof cover);
            REQUIRE(material_cover(cmd.a, cmd.b, cmd.c, cover, sizeof cover - 1) == MATERIAL_INVALID);
            REQUIRE(material_cover(cmd.a, cmd.b, cmd.c + 1, cover, sizeof cover) == MATERIAL_STALE);
            out.rc = material_cover(cmd.a, cmd.b, cmd.c, cover, sizeof cover);
            break;
        case 18: {
            struct avh_telemetry telemetry;
            read_exact(&telemetry, sizeof telemetry);
            REQUIRE(material_native_telemetry(cmd.a, &telemetry, sizeof telemetry - 1) ==
                    MATERIAL_INVALID);
            out.rc = material_native_telemetry(cmd.a, &telemetry, sizeof telemetry);
            break;
        }
        case 19:
            REQUIRE(cmd.d <= sizeof cover);
            read_exact(cover, cmd.d);
            REQUIRE(material_native_cover(cmd.a, cmd.b, cmd.c + 1, cover, cmd.d, cmd.e) ==
                    MATERIAL_STALE);
            REQUIRE(material_native_cover(cmd.a, cmd.b, cmd.c, 0, cmd.d, cmd.e) ==
                    MATERIAL_INVALID);
            out.rc = material_native_cover(cmd.a, cmd.b, cmd.c, cover, cmd.d, cmd.e);
            break;
        default:
            quit(200);
        }
        REQUIRE(material_status(&out.info, sizeof out.info) == 0);
        out.peak = (uint32_t)material_heap_peak();
        if (out.info.focus && out.info.frame) {
            uint8_t *px = material_native_pixels(out.info.focus, out.info.frame);
            out.pixels_ok = (px == arena) ? 1u : 0u;
        } else {
            out.pixels_ok = 1u;
        }
        write_exact(&out, sizeof out);
        /* NativeSound starts with the 13 signed EQ band gains. */
        if (cmd.op == 8 && out.rc == 0)
            write_exact(snap, 13);
        if (cmd.op == 13 && out.rc == 0)
            write_exact(arena, MATERIAL_WIDTH * MATERIAL_HEIGHT * 4u);
    }
}

__attribute__((used, noreturn)) static void measured(uint32_t used) {
    REQUIRE(used > 0 && used < COMPACT_STACK);
    write_exact(&used, sizeof used);
    quit(0);
}

/* Paint the dedicated 48 KiB private stack, install the guard canary at its
 * floor, switch SP to its top, run exercise(), verify the guard word, and
 * compute exact touched stack bytes without adding a C frame during scan. */
__attribute__((naked, noreturn)) void _start(void) {
    __asm__ volatile("ldr r0, =private_stack\n"
                     "ldr r1, =49152\n"
                     "add r2, r0, r1\n"
                     "1: mvn r3, r0\n"
                     "str r3, [r0], #4\n"
                     "cmp r0, r2\n"
                     "blo 1b\n"
                     "ldr r0, =private_stack\n"
                     "ldr r3, =0xabc75192\n"
                     "str r3, [r0]\n"
                     "mov r4, sp\n"
                     "mov sp, r2\n"
                     "bl exercise\n"
                     "ldr r0, =private_stack\n"
                     "ldr r3, [r0]\n"
                     "ldr r1, =0xabc75192\n"
                     "cmp r3, r1\n"
                     "beq 2f\n"
                     "mov sp, r4\n"
                     "mov r0, #245\n"
                     "b quit\n"
                     "2: add r0, r0, #4\n"
                     "ldr r1, =49152\n"
                     "ldr r2, =private_stack\n"
                     "add r2, r2, r1\n"
                     "3: mvn r3, r0\n"
                     "ldr r1, [r0]\n"
                     "cmp r3, r1\n"
                     "bne 4f\n"
                     "add r0, r0, #4\n"
                     "cmp r0, r2\n"
                     "blo 3b\n"
                     "4: sub r0, r2, r0\n"
                     "mov sp, r4\n"
                     "b measured\n"
                     ".ltorg\n");
}
