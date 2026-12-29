/* Link-only consumer for the exact freestanding ARM application object. This
 * test owns its buffers. Only this file uses Linux read/write/exit for the
 * development computer. It is excluded from the delivered application. */
#include "../port/material_home.h"
_Static_assert(sizeof(struct material_info) == 60, "status layout");
_Static_assert(sizeof(struct material_port) == 52, "port layout");
_Static_assert(sizeof(struct material_msg) == 20, "message layout");

_Static_assert(sizeof(struct material_now) == 256, "playback layout");
static struct material_now now;
static _Alignas(16) uint8_t arena[MATERIAL_HEAP_MIN];
static uint8_t scratch[MATERIAL_SETTINGS_MAX], saved[MATERIAL_SETTINGS_MAX];
static uint8_t frame[MATERIAL_WIDTH * MATERIAL_HEIGHT * 4];
static uint32_t saved_size, changes, stores, revokes, focus_before, revoked;
static int syscall3(uint32_t n, uint32_t fd, void *p, uint32_t len) {
    register uint32_t a __asm__("r0") = fd;
    register void *b __asm__("r1") = p;
    register uint32_t c __asm__("r2") = len;
    register uint32_t d __asm__("r7") = n;
    __asm__ volatile("svc 0" : "+r"(a) : "r"(b), "r"(c), "r"(d) : "cc", "memory");
    return (int)a;
}
__attribute__((noreturn)) static void quit(uint32_t code) {
    syscall3(1, code, 0, 0);
    __builtin_unreachable();
}
#define REQUIRE(expr)                                                                          \
    do {                                                                                       \
        if (!(expr))                                                                           \
            quit(__LINE__);                                                                    \
    } while (0)
void material_board_fault(uint32_t reason) { quit(246 + reason); }
static void transfer(int input, void *data, size_t size) {
    uint8_t *p = data;
    while (size) {
        int n = syscall3(input ? 3 : 4, input ? 0 : 1, p, size);
        REQUIRE(n > 0 && (size_t)n <= size);
        p += n;
        size -= n;
    }
}
static void hide(void *ctx, uint32_t focus) {
    REQUIRE(ctx && focus);
    revokes++;
    focus_before = focus;
}
static int32_t store(void *ctx, const uint8_t *data, size_t n) {
    REQUIRE(ctx && n > 0 && n <= sizeof(saved));
    saved_size = n;
    for (size_t i = 0; i < n; i++)
        saved[i] = data[i];
    stores++;
    return 0;
}
static int32_t output(void *ctx, const struct material_info *s, uint32_t flags) {
    REQUIRE(ctx && s->focus && s->focus != focus_before);
    REQUIRE(s->brightness <= 100 && s->brightness >= 4);
    int16_t value = 99;
    REQUIRE(material_setting(s->revision - 1, "monitor_db", 10, &value) == MATERIAL_STALE &&
            value == 99);
    REQUIRE(material_setting(s->revision, "updater", 7, &value) == MATERIAL_INVALID &&
            value == 99);
    REQUIRE(material_setting(s->revision, "monitor_db", 10, &value) == 0 && value <= 0 &&
            value >= -60);
    changes = flags;
    if (flags & MATERIAL_FRAME) {
        REQUIRE(material_blit(s->focus, s->frame - 1, frame, sizeof(frame), 3360,
                              MATERIAL_RGBA) == MATERIAL_STALE);
        REQUIRE(material_blit(s->focus, s->frame, frame, sizeof(frame) - 1, 3360,
                              MATERIAL_RGBA) == MATERIAL_SPACE);
        REQUIRE(material_blit(s->focus, s->frame, frame, sizeof(frame), 3360, MATERIAL_RGBA) ==
                0);
        if (revoked) {
            revoked = 0;
            return MATERIAL_STALE;
        }
    }
    return 0;
}
static int32_t next(void *ctx, struct material_msg *msg) {
    REQUIRE(ctx);
    struct material_info s;
    REQUIRE(material_status(&s, sizeof s) == 0);
    transfer(0, &s, offsetof(struct material_info, session));
    uint32_t counters[] = {changes, stores, revokes, material_heap_peak()};
    transfer(0, counters, sizeof counters);
    transfer(0, &s.session, sizeof(s) - offsetof(struct material_info, session));
    changes = 0;
    for (;;) {
        transfer(1, msg, sizeof *msg);
        if (msg->kind == MATERIAL_PLAYBACK) {
            transfer(1, &now, sizeof now);
            REQUIRE(material_playback(s.focus, &now, sizeof(now) - 1) == MATERIAL_INVALID);
            return 0;
        } else if (msg->kind == 100) {
            REQUIRE(s.focus && s.frame);
            transfer(0, frame, sizeof frame);
        } else if (msg->kind == 101) {
            int16_t in[10] = {0}, out[5] = {0};
            REQUIRE(material_audio_prepare(s.sound_revision, 48000, 10, 5) == 0);
            in[8] = 20000;
            REQUIRE(material_audio(in, 10, out, 5) == 5);
            REQUIRE(out[3] > 0 && !out[0] && !out[1] && !out[2] && !out[4]);
            REQUIRE(material_audio_prepare(s.sound_revision, 48000, 2, 2) == 0);
            in[0] = 10000;
            REQUIRE(material_audio(in, 2, out, 2) == 2);
            REQUIRE(out[0] > 0);
            REQUIRE(material_audio_stop() == 0);
        } else if (msg->kind == 105) {
            REQUIRE(material_blit(s.focus, s.frame, frame, sizeof(frame), 1696,
                                  MATERIAL_UYVY) == 0);
            /* Two dark Home background pixels outside the navigation rail. */
            REQUIRE(frame[1601] == 32 && frame[1603] == 32);
            REQUIRE(material_blit(s.focus, s.frame, frame, sizeof(frame), 3360,
                                  MATERIAL_RGBA) == 0);
        } else if (msg->kind == 102) {
            /* Revoke while a new frame is in the caller's back buffer. */
            revoked = 1;
        } else if (msg->kind == 103) {
            REQUIRE(!s.focus && focus_before);
            REQUIRE(material_blit(focus_before, 0, frame, sizeof(frame), 3360, MATERIAL_RGBA) ==
                    MATERIAL_STALE);
            REQUIRE(material_event(focus_before, MATERIAL_UP, 676, 264, 1) == MATERIAL_STALE);
        } else if (msg->kind == 104) {
            /* Exercise repeated image replacement on the minimum arena. */
            REQUIRE(!s.focus);
            for (int i = 0; i < 3; i++)
                REQUIRE(material_wallpaper(frame, 840 * 480 * 3) == 0);
            REQUIRE(material_wallpaper(0, 0) == 0);
        } else
            return 0;
    }
}
__attribute__((used, noinline)) static void exercise(void) {
    REQUIRE(material_abi() == MATERIAL_ABI_V1);
    REQUIRE(material_memory(arena + 1, sizeof(arena) - 1) == MATERIAL_INVALID);
    REQUIRE(material_memory(arena, sizeof(arena)) == 0);
    REQUIRE(material_memory(arena, sizeof(arena)) == MATERIAL_STATE);
    REQUIRE(material_start(29974208, 1, (const uint8_t *)"bad", 3) == MATERIAL_BAD_PROFILE);
    struct material_port port = {
        MATERIAL_ABI_V1, sizeof port,    &stores, 29974208, MATERIAL_DAY,
        scratch,         sizeof scratch, 0,       next,     output,
        store,           hide,           &now};
    REQUIRE(material_run(&port) == 0);
    REQUIRE(saved_size && revokes && stores);
    REQUIRE(material_start(port.local_minutes, port.lights, saved, saved_size) == 0);
    REQUIRE(material_resume() & MATERIAL_FRAME);
    struct material_info s;
    REQUIRE(material_status(&s, sizeof s) == 0);
    REQUIRE(s.page == MATERIAL_PAGE_HOME && s.focus != focus_before);
    REQUIRE(material_save(s.revision, 0, 0) == (int)saved_size);
    REQUIRE(material_save(s.revision, scratch, sizeof scratch) == (int)saved_size);
    for (size_t i = 0; i < saved_size; i++)
        REQUIRE(scratch[i] == saved[i]);
    REQUIRE(material_suspend(s.focus) == 0 && material_stop() == 0);
    transfer(0, &saved_size, sizeof saved_size);
    transfer(0, saved, saved_size);
}

/* A high-water mark for the entire independent consumer, including its
 * callbacks. This measures touched words, not an upper bound on stack usage.
 * Only the test process has a private 256 KiB area below its initial SP.
 * Paint and scan in assembly so measuring does not add a C stack frame. */
__attribute__((used, noreturn)) static void measured(uint32_t used) {
    REQUIRE(used > 0 && used < 256 * 1024);
    transfer(0, &used, sizeof used);
    quit(0);
}
__attribute__((naked, noreturn)) void _start(void) {
    __asm__ volatile("sub r0, sp, #262144\n"
                     "1: mvn r1, r0\n"
                     "str r1, [r0], #4\n"
                     "cmp r0, sp\n"
                     "blo 1b\n"
                     "bl exercise\n"
                     "sub r0, sp, #262144\n"
                     "2: mvn r1, r0\n"
                     "ldr r2, [r0]\n"
                     "cmp r1, r2\n"
                     "bne 3f\n"
                     "add r0, r0, #4\n"
                     "cmp r0, sp\n"
                     "blo 2b\n"
                     "3: sub r0, sp, r0\n"
                     "b measured\n");
}
