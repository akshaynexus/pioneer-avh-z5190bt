/* Cooperative Home application for the CVJ2791-G controller.
 * This is an experimental, image-specific board binding. No bootloader,
 * flash, interrupt, watchdog, GPIO, LCD clock or backlight register writes.
 * Absolute function addresses live in controller.ld. */
#include "../material_home.h"
#include "light.h"
#include "clock.h"
#include "sound.h"
#if !defined(AVH_SOUND_SEED_API) || AVH_SOUND_SEED_API != 1
#error "panel/port/avh811/sound.h must define AVH_SOUND_SEED_API == 1"
#endif
#include "sources.h"

_Static_assert(sizeof(uintptr_t) == 4 && sizeof(struct material_info) == 60, "ARM32 only");
enum {
    WIDTH = MATERIAL_WIDTH,
    HEIGHT = MATERIAL_HEIGHT,
    PIXELS = WIDTH * HEIGHT,
    ARENA = 0x1c0000u,
    FIRST = 0xa11b0ec8u,
    LOCAL = 0xa11b0f00u,
    STACK_TOP = LOCAL + 65536u,
    RESERVED_END = STACK_TOP + ARENA,
    LIMIT = 0xa15effffu,
    KEEP = 0x100000u,
    COOKIE = 0x484f4d45u,
    GUARD = 0xabc75192u,
    HOME_ID = 43,
    STOCK_GRACE_MS = 2000,
    PRESENT_TIMEOUT_MS = 3000,
    LIGHT_POLL_MS = 250,
    LIGHT_MAX_RETRIES = 4,
    CLOCK_POLL_MS = 1000,
    SOURCE_POLL_MS = 250,
    IDLE_SPINS = 64
};
_Static_assert(ARENA == 0x1c0000u && ARENA >= PIXELS * 4u, "arena must hold 840x480 RGBA surface");
_Static_assert(FIRST == 0xa11b0ec8u && LOCAL == 0xa11b0f00u && FIRST < LOCAL, "local RAM follows heap start");
_Static_assert(STACK_TOP == 0xa11c0f00u && (STACK_TOP & 15u) == 0u, "16-byte aligned arena base");
_Static_assert(RESERVED_END == 0xa1380f00u && RESERVED_END - FIRST == 0x1d0038u, "exact boot reservation");
_Static_assert(RESERVED_END <= LIMIT - KEEP, "at least 1 MiB stock heap headroom after reservation");
struct event {
    uint32_t kind, target;
    int32_t x, y;
};
extern void stock_constructor(void);
extern void *stock_morecore(uint32_t);
extern uint32_t stock_dispatch(uint32_t, const struct event *);
extern uint32_t stock_drain(void);
extern uint32_t stock_tick(void);
extern uint32_t stock_window(void);
extern void stock_invalidate(uint16_t *);
extern uint32_t stock_present(const void *);
extern uint32_t __data_start[], __data_end[], __data_load[], __zero_start[], __zero_end[];
extern volatile uint32_t __stack_floor[];
extern uint32_t __stack_top[];
extern int32_t avh_call(int32_t (*fn)(void *), void *argument);
extern int32_t material_native_start(uint8_t *, size_t, uint32_t);
extern uint8_t *material_native_pixels(uint32_t, uint32_t);
extern int32_t material_native_display_report(uint32_t focus, uint32_t backlight, uint32_t limit);

static inline uint32_t word(uintptr_t a) { return *(volatile const uint32_t *)a; }
static inline uint8_t byte(uintptr_t a) { return *(volatile const uint8_t *)a; }
static inline uint32_t load(const uint32_t *v) { return __atomic_load_n(v, __ATOMIC_ACQUIRE); }
static inline void store(uint32_t *v, uint32_t x) { __atomic_store_n(v, x, __ATOMIC_RELEASE); }

/* One frame shared under an exclusive, non-blocking lease. Only task 31
 * owns the input queue. An in-progress display flip never needs to wait
 * for a UI event or a new allocation. Keep the first 24 words and existing
 * offsets through the touch queue stable. */
enum { CONTACTS = 8 };
static struct {
    uint32_t cookie, busy, disabled, visible, lost, repaint;
    uint32_t started, tracking, pressed, origin, focus, frame, root, pending, since;
    uint8_t *arena;
    uint8_t *pixels;
    /* claimed is UI-task only. It survives an interruption until the
     * corresponding release so stale drag/UP samples cannot operate stock. */
    uint32_t claimed, last, peak, page, revision, detail, sound_revision;
    uint32_t bypass, queued;
    struct {
        struct event message;
        uint32_t ms;
    } contacts[CONTACTS];
    uint32_t cancel, ignoring, claimed_ms, ignore_ms, pending_report_only;
    uint32_t ever_visible, tainted, taint_inval;
    uint32_t brightness, light_armed, light_dirty, light_retries, light_sampled, light_sample_ms;
    struct avh_light_state light;
    uint32_t source, session;
    uint32_t want_select, select_source, want_query;
    uint32_t return_home, selecting;
    uint32_t proj_packed, source_sampled, source_sample_ms;
    uint32_t last_fb_session, last_fb_source, last_fb_state, last_fb_item;
    struct avh_clock_state clock;
    uint32_t local, clock_sampled, clock_sample_ms;
    uint32_t sound_blocked;
} state;

_Static_assert(offsetof(__typeof__(state), cookie) == 0u * 4u, "state.cookie offset");
_Static_assert(offsetof(__typeof__(state), arena) == 15u * 4u, "state.arena offset");
_Static_assert(offsetof(__typeof__(state), pixels) == 16u * 4u, "state.pixels offset");
_Static_assert(offsetof(__typeof__(state), sound_revision) == 23u * 4u, "state.sound_revision offset");
_Static_assert(offsetof(__typeof__(state), bypass) == 24u * 4u, "state.bypass offset");
_Static_assert(offsetof(__typeof__(state), queued) == 25u * 4u, "state.queued offset");
_Static_assert(offsetof(__typeof__(state), contacts) == 26u * 4u, "state.contacts offset");
_Static_assert(sizeof(state.contacts) == CONTACTS * 20u, "state.contacts size");

static int reserved(void) {
    uint32_t brk = word(0xa06481c8);
    return brk >= RESERVED_END && brk <= LIMIT && load(&state.cookie) == COOKIE;
}
static int ready(void) { return reserved() && !load(&state.disabled); }
static int enter(void) { return !__atomic_exchange_n(&state.busy, 1, __ATOMIC_ACQUIRE); }
static void leave(void) { store(&state.busy, 0); }

/* The controller has already zeroed its BSS and copied its data. Claim both
 * local RAM (64 KiB) and the measured 0x1c0000 arena in one stock_morecore()
 * call before any task exists so no late allocator call can race other tasks.
 * Validate the exact claim before touching memory or publishing cookie. */
void avh_construct(void) {
    stock_constructor();
    if (word(0xa06481c8) ||
        (uintptr_t)__data_start != LOCAL ||
        (uintptr_t)__stack_floor != STACK_TOP - 49152u ||
        (uintptr_t)__stack_top != STACK_TOP ||
        (uintptr_t)__zero_end > (uintptr_t)__stack_floor ||
        (uintptr_t)stock_morecore(RESERVED_END - FIRST) != FIRST ||
        word(0xa06481c8) != RESERVED_END)
        return;
    volatile uint32_t *out = __data_start;
    const uint32_t *in = __data_load;
    while (out < __data_end)
        *out++ = *in++;
    for (out = __zero_start; out < __zero_end; ++out)
        *out = 0;
    avh_light_reset(&state.light);
    *__stack_floor = GUARD;
    store(&state.cookie, COOKIE);
}

/* Both the logical stack (including sub-windows per 0x325f14) and the actual
 * top-level window must say Home. Service mode, inhibited redraw, a different
 * root or any popup/sub-window yields. */
static uint32_t owner(void) {
    if (stock_window() != HOME_ID || word(0xa018b194))
        return 0;
    for (int cat = 21; cat >= 0; --cat) {
        uint8_t n = byte(0xa0515910 + (uintptr_t)cat);
        if (!n)
            continue;
        if (n > 4)
            return 0;
        uintptr_t entry = 0xa0515910 + ((((uintptr_t)cat << 2) + (uintptr_t)(n - 1u)) << 4);
        if (word(entry + 0x44) != HOME_ID || byte(entry + 0x48) != 0)
            return 0;
        break;
    }
    uint32_t count = word(0xa018b2ac);
    if (!count || count > 32)
        return 0;
    uint32_t root = word(0xa0530834);
    if (root < 0xa0005000 || root >= 0xa0d923a8 || (root & 3))
        return 0;
    return word(0xa018b228 + 4 * count) == root ? root : 0;
}

/* Descriptor 9 on both normal slots is the only supported 32-bit scanout path.
 * The service path switches the same addresses to format 7 (RGB565); checking
 * both slots and presenter metadata rejects partial or active format switches. */
static uintptr_t back(void) {
    uint32_t slot = word(0xa031de14);
    if (slot > 1 || word(0xa031de10) != 1 - slot)
        return 0;
    if (word(0xa031de2c) != 0xa031da5c || word(0xa031da60) != WIDTH ||
        word(0xa031da64) != HEIGHT || word(0xa031da70) != 9)
        return 0;
    uint32_t fmt = (9u << 16) | WIDTH;
    if (word(0xa0641da8) != 0xa9a252e0u || (word(0xa0641dac) & 0xffffffu) != fmt ||
        word(0xa0641db0) != 0xa9baeee0u || (word(0xa0641db4) & 0xffffffu) != fmt)
        return 0;
    return slot ? 0xa9baeee0u : 0xa9a252e0u;
}

static void invalidate(void) {
    uint16_t rect[4];
    stock_invalidate(rect);
}
static void deactivate_services(void) {
    state.sound_blocked = 0;
    avh_sound_cancel();
    state.light_armed = 0;
    state.light_dirty = 0;
    state.light_retries = 0;
    state.light_sampled = 0;
    state.clock_sampled = 0;
    state.want_select = 0;
    state.select_source = 0;
    state.want_query = 0;
    state.proj_packed = 0;
    state.source_sampled = 0;
    state.last_fb_session = 0;
    state.last_fb_source = 0;
    state.last_fb_state = 0;
    state.last_fb_item = 0;
    if (state.light.active && owner() && back())
        avh_light_restore_stock(&state.light);
    avh_light_reset(&state.light);
}
static void abandon(void) {
    uint32_t defer_inval = load(&state.tainted) && word(0xa018b194);
    store(&state.disabled, 1);
    store(&state.visible, 0);
    store(&state.ever_visible, 0);
    store(&state.lost, defer_inval ? 1u : 0u);
    store(&state.repaint, 0);
    store(&state.cancel, 0);
    store(&state.root, 0);
    store(&state.focus, 0);
    store(&state.pressed, 0);
    state.pixels = 0;
    state.frame = state.pending = state.pending_report_only = state.tracking = state.ignoring = 0;
    state.taint_inval = 0;
    state.return_home = 0;
    deactivate_services();
    if (!word(0xa018b194))
        invalidate();
}

struct request {
    uint32_t op, ms, value, local;
    const struct material_now *now;
    const struct avh_sound_seed *seed;
    uint16_t x, y;
};
enum {
    OPEN = 100,
    HIDE = 101,
    CLOCK = 102,
    REPORT = 103,
    PLAYBACK = 104,
    PROJECTION = 105,
    SEED = 106
};
/* All Rust entry points run on a dedicated stack. A panic permanently
 * retires this UI instance and returns to the original controller task. */
static int32_t application(void *arg) {
    const struct request *r = arg;
    int32_t flags;
    if (r->op == OPEN) {
        if (!state.started) {
            int32_t code = material_native_start(state.arena, ARENA, r->local);
            if (code)
                return code;
            state.started = 1;
            state.local = r->local;
            if (r->value <= MATERIAL_NIGHT && r->value != state.light.last_lights) {
                int32_t clk = material_clock(r->local, r->value);
                if (clk < 0)
                    return clk;
            }
        } else if (r->local != state.local ||
                   (r->value <= MATERIAL_NIGHT && r->value != state.light.last_lights)) {
            uint32_t lights_arg = r->value <= MATERIAL_NIGHT
                                      ? r->value
                                      : (state.light.last_lights <= MATERIAL_NIGHT
                                             ? state.light.last_lights
                                             : MATERIAL_UNKNOWN);
            int32_t clk = material_clock(r->local, lights_arg);
            if (clk < 0)
                return clk;
            state.local = r->local;
        }
        flags = material_resume();
        if (flags >= 0 && state.return_home) {
            struct material_info tmp;
            if (material_status(&tmp, sizeof tmp) || !tmp.focus)
                return MATERIAL_STATE;
            int32_t hflags = material_event(tmp.focus, MATERIAL_HOME, 0, 0, r->ms);
            if (hflags < 0)
                return hflags;
            state.return_home = 0;
            flags |= hflags;
        }
    } else if (r->op == HIDE) {
        return material_suspend(load(&state.focus));
    } else if (r->op == CLOCK) {
        flags = material_clock(r->local, r->value);
        if (flags >= 0)
            state.local = r->local;
    } else if (r->op == REPORT) {
        flags = material_native_display_report(load(&state.focus), r->value,
                                               state.light.reported_limit);
    } else if (r->op == PLAYBACK) {
        if (!r->now)
            return MATERIAL_INVALID;
        flags = material_playback(load(&state.focus), r->now, sizeof *r->now);
        if (flags == MATERIAL_STALE)
            return 0;
    } else if (r->op == PROJECTION) {
        flags = material_projection((uint8_t)(r->value & 0xffu),
                                    (uint8_t)((r->value >> 8) & 0xffu),
                                    (uint8_t)((r->value >> 16) & 0xffu),
                                    (uint8_t)((r->value >> 24) & 0xffu));
    } else if (r->op == SEED) {
        if (!r->seed)
            return MATERIAL_INVALID;
        flags = avh_sound_seed(r->seed);
    } else {
        if (r->op == MATERIAL_UP && state.sound_blocked) {
            /* Rust is still pressed: report the common lock before applying
             * the action, without changing the frame or blocking navigation. */
            const struct avh_tone locked = {0};
            if (material_native_tone_seed(&locked, sizeof locked) != MATERIAL_STATE)
                return MATERIAL_STATE;
        }
        if (r->op != MATERIAL_MOVE)
            state.sound_blocked = 0;
        flags = material_event(load(&state.focus), r->op, r->x, r->y, r->ms);
    }
    if (flags < 0)
        return flags;
    struct material_info s;
    if (material_status(&s, sizeof s) || !s.focus || !s.frame)
        return MATERIAL_STATE;
    store(&state.focus, s.focus);
    state.frame = s.frame;
    state.peak = material_heap_peak();
    state.page = s.page;
    state.detail = s.detail;
    state.revision = s.revision;
    state.sound_revision = s.sound_revision;
    state.brightness = s.brightness;
    state.source = s.source;
    state.session = s.session;
    if (avh_sound_capture(s.revision, s.sound_revision) < 0)
        avh_sound_cancel();
    state.pixels = material_native_pixels(s.focus, s.frame);
    return state.pixels == state.arena ? flags : MATERIAL_STATE;
}
static int32_t run_request(const struct request *r) {
    if (*__stack_floor != GUARD) {
        abandon();
        return MATERIAL_STATE;
    }
    int32_t result = avh_call(application, (void *)r);
    if (*__stack_floor != GUARD || result < 0 || (result & MATERIAL_FACTORY)) {
        abandon();
        return MATERIAL_STATE;
    }
    if (result & MATERIAL_FRAME) {
        if (!state.pending) {
            state.since = r->ms;
            state.pending_report_only = (r->op == REPORT);
        } else if (r->op != REPORT) {
            state.pending_report_only = 0;
        }
        state.pending = 1;
        invalidate();
    }
    return result;
}
static int32_t issue(uint32_t op, uint32_t ms, uint32_t value, const struct material_now *now,
                     uint16_t x, uint16_t y) {
    struct request r = {op, ms, value, 0, now, 0, x, y};
    return run_request(&r);
}
static int32_t issue_open(uint32_t ms, uint32_t lights, uint32_t local) {
    struct request r = {OPEN, ms, lights, local, 0, 0, 0, 0};
    return run_request(&r);
}
static int32_t issue_clock(uint32_t ms, uint32_t local, uint32_t lights) {
    struct request r = {CLOCK, ms, lights, local, 0, 0, 0, 0};
    return run_request(&r);
}
static int32_t issue_seed(uint32_t ms, const struct avh_sound_seed *seed) {
    struct request r = {SEED, ms, 0, 0, 0, seed, 0, 0};
    return run_request(&r);
}

/* Read current stock EQ/subwoofer state on Task 31's stock stack when a seed
 * is requested and apply it into Rust on the private stack via SEED. Kept
 * noinline so struct avh_sound_seed never inflates avh_drain's stack frame. */
__attribute__((noinline))
static int sync_sound_seed(uint32_t now, uint32_t root, int allow_pending) {
    if (load(&state.disabled) || load(&state.lost) || load(&state.bypass) ||
        !load(&state.focus) || !load(&state.visible) || load(&state.pressed) ||
        state.ignoring || (!allow_pending && avh_sound_pending()) || owner() != root || !back())
        return 0;
    struct avh_sound_seed seed;
    if (!avh_sound_read_stock(&seed))
        return 0;
    if (load(&state.disabled) || load(&state.lost) || load(&state.bypass) ||
        !load(&state.focus) || !load(&state.visible) || load(&state.pressed) ||
        state.ignoring || avh_sound_pending() || owner() != root || !back())
        return 0;
    return issue_seed(now, &seed) >= 0 ? 1 : -1;
}

static void release(void) {
    store(&state.visible, 0);
    store(&state.ever_visible, 0);
    deactivate_services();
    if (load(&state.focus) && issue(HIDE, 0, 0, 0, 0, 0) < 0)
        return;
    store(&state.focus, 0);
    store(&state.root, 0);
    store(&state.pressed, 0);
    store(&state.repaint, 0);
    store(&state.cancel, 0);
    state.frame = state.tracking = state.pending = state.pending_report_only = state.ignoring = 0;
    state.pixels = 0;
}

/* On Task 31 under visible ownership, check the shared Stage/tone gate
 * during a hold and again before UP. Value changes can be acknowledgements. */
static void check_sound_permission(void) {
    if (state.page != MATERIAL_PAGE_SETTINGS || state.sound_blocked)
        return;
    uint32_t mode = stock_speaker_mode(), ready = stock_stage_ready(), allowed = 0;
    if ((mode == AVH_MODE_STANDARD || mode == AVH_MODE_NETWORK) &&
        (ready == 1u || ready == 2u))
        (void)stock_audio_can_stage(&allowed);
    state.sound_blocked = allowed != 1u;
    /* Preserve the Stage page's live refresh after denial, independently
     * of rejecting the gesture. The catalog's second leaf is Stage. */
    if (state.sound_blocked && state.detail == 2u && !avh_sound_state.stage_dirty)
        avh_stage_resync();
}

static void dispatch_contacts(uint32_t ms) {
    uint32_t root = load(&state.root);
    for (unsigned i = 0; i < state.queued; ++i) {
        const struct event *msg = &state.contacts[i].message;
        uint32_t now = state.contacts[i].ms, kind = msg->kind;
        if (!load(&state.focus) || load(&state.lost) || load(&state.disabled) ||
            load(&state.bypass) || !load(&state.visible))
            return;
        if (ms - now > 3000 || owner() != root || !back()) {
            store(&state.visible, 0);
            store(&state.lost, 1);
            return;
        }
        uint32_t op = kind == 0 ? MATERIAL_DOWN : kind == 1 ? MATERIAL_UP : MATERIAL_MOVE;
        if (state.ignoring) {
            if (op == MATERIAL_UP) {
                state.ignoring = 0;
                continue;
            }
            if (now - state.ignore_ms <= 3000) {
                state.ignore_ms = now;
                continue;
            }
            state.ignoring = 0;
        }
        if (load(&state.pressed) && now - state.last > 3000) {
            store(&state.pressed, 0);
            if (issue(MATERIAL_CANCEL, now, 0, 0, 0, 0) < 0)
                return;
        }
        int zero_coord = msg->y == 0 && (msg->x == 0 || msg->x == 20);
        if (zero_coord || (uint32_t)msg->x >= WIDTH || (uint32_t)msg->y >= HEIGHT) {
            /* Anomalous zero-coordinate ((20,0) compact or (0,0) wide) or
             * out-of-range/sentinel contact: cancel any active press cleanly
             * without firing any target, and ignore held/repeated kind==0
             * through UP so no phantom MATERIAL_DOWN can fire. */
            if (load(&state.pressed)) {
                store(&state.pressed, 0);
                if (issue(MATERIAL_CANCEL, now, 0, 0, 0, 0) < 0)
                    return;
            }
            if (op != MATERIAL_UP) {
                state.ignoring = 1;
                state.ignore_ms = now;
            }
        } else if (!load(&state.disabled)) {
            uint32_t pressed = load(&state.pressed);
            int blocking_pending = state.pending && !state.pending_report_only;
            if (!pressed && op == MATERIAL_DOWN && !blocking_pending) {
                int seeded = sync_sound_seed(now, root, 1);
                if (seeded < 0 || !load(&state.focus) || load(&state.lost) ||
                    load(&state.disabled) || load(&state.bypass) || !load(&state.visible) ||
                    owner() != root || !back())
                    return;
            }
            if (!pressed && op == MATERIAL_DOWN && blocking_pending) {
                state.ignoring = 1;
                state.ignore_ms = now;
            } else if (pressed || op == MATERIAL_DOWN) {
                if (op == MATERIAL_DOWN && pressed)
                    op = MATERIAL_MOVE;
                if (op == MATERIAL_UP)
                    check_sound_permission();
                store(&state.pressed, op != MATERIAL_UP);
                state.last = now;
                int32_t flags = issue(op, now, 0, 0, (uint16_t)msg->x, (uint16_t)msg->y);
                if (flags < 0)
                    return;
                if (flags & MATERIAL_LIGHT) {
                    state.light_armed = 1;
                    state.light_dirty = 1;
                    state.light_retries = 0;
                }
                if (flags & MATERIAL_SELECT_SOURCE) {
                    state.want_select = 1;
                    state.select_source = state.source;
                }
                if (flags & MATERIAL_QUERY)
                    state.want_query = 1;
            }
        }
    }
}

static void apply_light_once(void) {
    if (!state.light_armed || !state.light_dirty)
        return;
    int32_t rc = avh_light_sync(&state.light, state.brightness);
    if (rc == AVH_LIGHT_OK || rc == AVH_LIGHT_UNCHANGED) {
        state.light_dirty = 0;
        state.light_retries = 0;
    } else if (rc == AVH_LIGHT_INVALID || ++state.light_retries >= LIGHT_MAX_RETRIES) {
        state.light_dirty = 0;
    }
}

/* Read-only playback and wired projection feedback on Task 31's stock stack.
 * Delivered into Rust via avh_call only when state actually changes. Kept
 * noinline so struct material_now (256 B) stays out of avh_drain's frame. */
__attribute__((noinline))
static void sync_source_feedback(uint32_t now, uint32_t root) {
    if (load(&state.disabled) || load(&state.lost) || load(&state.bypass) ||
        !load(&state.focus) || !load(&state.visible) || load(&state.pressed) ||
        owner() != root || !back())
        return;
    int forced = state.want_query != 0;
    if (!forced &&
        (state.pending || (state.source_sampled && now - state.source_sample_ms < SOURCE_POLL_MS)))
        return;
    state.want_query = 0;
    state.source_sampled = 1;
    state.source_sample_ms = now;

    uint8_t cfg = 0, allow = 0, act = 0, step = 0;
    avh_source_projection(&cfg, &allow, &act, &step);
    uint32_t packed = (uint32_t)cfg | ((uint32_t)allow << 8) | ((uint32_t)act << 16) |
                      ((uint32_t)step << 24);
    if (packed != state.proj_packed) {
        if (issue(PROJECTION, now, packed, 0, 0, 0) < 0)
            return;
        state.proj_packed = packed;
    }

    if (load(&state.disabled) || load(&state.lost) || load(&state.bypass) ||
        !load(&state.focus) || !load(&state.visible) || load(&state.pressed) ||
        owner() != root || !back())
        return;
    uint32_t sess = state.session;
    uint32_t src = state.source;
    if (sess != 0u && src >= MATERIAL_BLUETOOTH && src <= MATERIAL_AUX) {
        struct material_now fb;
        if (avh_source_playback(sess, src, &fb)) {
            if (sess != state.last_fb_session || src != state.last_fb_source ||
                fb.state != state.last_fb_state || fb.item != state.last_fb_item) {
                if (issue(PLAYBACK, now, 0, &fb, 0, 0) < 0)
                    return;
                state.last_fb_session = sess;
                state.last_fb_source = src;
                state.last_fb_state = fb.state;
                state.last_fb_item = fb.item;
            }
        }
    }
}

/* Task-31 service bridge. Runs only outside avh_call() while Material Home
 * holds a live, visible, validated Home grant. Never overrides factory
 * illumination or sound before explicit user edits, and never fights a later
 * stock override once a one-shot light request has been applied. */
static void sync_services(uint32_t now) {
    uint32_t root = load(&state.root);
    if (load(&state.disabled) || load(&state.lost) || load(&state.bypass) ||
        !load(&state.focus) || !load(&state.visible) || owner() != root || !back())
        return;
    if (state.light_armed && state.light_dirty && state.light_retries == 0)
        apply_light_once();
    if (!load(&state.pressed) && !state.pending) {
        int do_clock = !state.clock_sampled || now - state.clock_sample_ms >= CLOCK_POLL_MS;
        int do_light = !state.light_sampled || now - state.light_sample_ms >= LIGHT_POLL_MS;
        if (do_clock || do_light) {
            uint32_t next_local = state.local;
            uint32_t next_lights = state.light.last_lights;
            if (do_clock) {
                state.clock_sampled = 1;
                state.clock_sample_ms = now;
                next_local = avh_clock_read(&state.clock, now);
            }
            if (do_light) {
                state.light_sampled = 1;
                state.light_sample_ms = now;
                next_lights = avh_light_illumination();
            }
            if (next_local != state.local || next_lights != state.light.last_lights) {
                if (!do_light)
                    next_lights = avh_light_illumination();
                int32_t clk = issue_clock(now, next_local, next_lights);
                if (clk < 0)
                    return;
                state.light.last_lights = (uint8_t)next_lights;
                if (state.light_armed && (clk & MATERIAL_LIGHT)) {
                    state.light_dirty = 1;
                    state.light_retries = 0;
                }
            }
            if (load(&state.disabled) || load(&state.lost) || load(&state.bypass) ||
                !load(&state.visible) || owner() != root || !back())
                return;
            if (do_light) {
                if (state.light_armed && state.light_dirty)
                    apply_light_once();
                if (!state.pending) {
                    uint32_t limit;
                    uint32_t actual = avh_light_report(&limit);
                    if (actual != state.light.reported_backlight ||
                        limit != state.light.reported_limit) {
                        state.light.reported_limit = limit;
                        if (issue(REPORT, now, actual, 0, 0, 0) < 0)
                            return;
                        state.light.reported_backlight = actual;
                    }
                }
            }
        }
    }
    if (!state.want_select)
        sync_source_feedback(now, root);
    if (!load(&state.disabled) && !load(&state.lost) && !load(&state.bypass) &&
        load(&state.focus) && load(&state.visible) && owner() == root && back()) {
        if (load(&state.pressed))
            check_sound_permission();
        if (avh_sound_pending())
            avh_sound_sync(now);
        if (!load(&state.pressed) && !state.ignoring && !avh_sound_pending())
            sync_sound_seed(now, root, 0);
    }
}

/* Called on task 31 after each ordinary message. The original event drain
 * still handles source, priority, popup, camera and update transitions. */
uint32_t avh_drain(void) {
    uint32_t result = stock_drain();
    if (!ready()) {
        if (reserved() && load(&state.tainted) && load(&state.lost) &&
            !word(0xa018b194) && back()) {
            store(&state.lost, 0);
            invalidate();
        }
        return result;
    }
    if (!enter())
        return result;
    uint32_t root = owner();
    uint32_t now = stock_tick();
    uint32_t focus = load(&state.focus);
    if (load(&state.bypass)) {
        abandon();
    } else if (load(&state.lost) || !root || !back() || (focus && load(&state.root) != root)) {
        uint32_t tainted = load(&state.tainted);
        uint32_t was_lost = load(&state.lost);
        uint32_t inhibited = word(0xa018b194);
        if (focus) {
            if (!inhibited) {
                store(&state.lost, 0);
                invalidate();
            } else {
                store(&state.lost, tainted ? 1u : 0u);
            }
            state.taint_inval = tainted ? 1u : 0u;
            release();
        } else if (tainted && was_lost) {
            if (!inhibited && back()) {
                store(&state.lost, 0);
                state.taint_inval = 1u;
                invalidate();
            }
        } else {
            store(&state.lost, 0);
            if (!tainted)
                state.taint_inval = 0u;
            release();
        }
    } else if (!focus) {
        if (load(&state.tainted)) {
            /* Keep state.arena untouched while a tainted back slot awaits
             * bounded restore or clean stock redraw in avh_present(). Request
             * one full stock invalidation (honoring redraw inhibit) without
             * looping. */
            state.tracking = 0;
            if (!state.taint_inval && !word(0xa018b194)) {
                state.taint_inval = 1u;
                invalidate();
            }
        } else {
            state.taint_inval = 0u;
            if (!state.tracking || load(&state.root) != root) {
                store(&state.root, root);
                state.tracking = 1;
                state.origin = now;
            } else if (now - state.origin >= STOCK_GRACE_MS) {
                if (!state.arena) {
                    /* Arena [STACK_TOP, RESERVED_END) was reserved once in
                     * avh_construct() before any task started; never call the
                     * stock allocator later. Require at least 1 MiB (KEEP) of
                     * unextended stock heap headroom at initial activation. */
                    uint32_t brk = word(0xa06481c8);
                    if (brk >= RESERVED_END && brk <= LIMIT - KEEP)
                        state.arena = (uint8_t *)(uintptr_t)STACK_TOP;
                } else if (state.arena != (uint8_t *)(uintptr_t)STACK_TOP) {
                    state.arena = 0;
                }
                if (!state.arena)
                    abandon();
                else {
                    uint32_t lights = avh_light_illumination();
                    uint32_t local = avh_clock_read(&state.clock, now);
                    store(&state.root, root);
                    if (issue_open(now, lights, local) >= 0) {
                        state.light.last_lights = (uint8_t)lights;
                        state.clock_sampled = 1;
                        state.clock_sample_ms = now;
                        avh_sound_request_seed();
                    }
                }
            }
        }
    } else if (state.pending && now - state.since >= PRESENT_TIMEOUT_MS) {
        abandon();
    } else {
        if (load(&state.cancel)) {
            store(&state.cancel, 0);
            state.ignoring = 0;
            if (load(&state.pressed)) {
                store(&state.pressed, 0);
                issue(MATERIAL_CANCEL, now, 0, 0, 0, 0);
            }
        }
        if (!load(&state.disabled) && state.queued)
            dispatch_contacts(now);
        if (!load(&state.disabled) && load(&state.pressed) && now - state.last > 3000) {
            store(&state.pressed, 0);
            issue(MATERIAL_CANCEL, now, 0, 0, 0, 0);
        }
        if (!load(&state.disabled) && !load(&state.lost) && !load(&state.bypass) &&
            load(&state.repaint)) {
            store(&state.repaint, 0);
            if (!state.pending) {
                state.pending = 1;
                state.since = now;
            }
            state.pending_report_only = 0;
            invalidate();
        }
        sync_services(now);
    }
    /* Immediately settle any preemption or bypass that arrived mid-pass. */
    if (!load(&state.disabled)) {
        if (load(&state.bypass)) {
            abandon();
        } else if (load(&state.focus) &&
                   (load(&state.lost) || owner() != load(&state.root) || !back())) {
            store(&state.lost, 0);
            invalidate();
            release();
        }
    }
    int do_select = 0;
    uint32_t select_target = 0;
    uint32_t select_root = 0;
    if (!load(&state.disabled) && !load(&state.lost) && !load(&state.bypass) &&
        load(&state.focus) && load(&state.visible) && state.want_select && !state.selecting) {
        uint32_t cur_root = owner();
        if (cur_root && cur_root == load(&state.root) && back()) {
            do_select = 1;
            select_target = state.select_source;
            select_root = cur_root;
            state.selecting = 1;
        }
        state.want_select = 0;
    }
    state.queued = 0;
    leave();

    /* Dispatch explicit source switch on Task 31's stock stack with NO lock
     * held so stock window/source transitions can run cleanly without deadlock. */
    if (do_select) {
        int ok = AVH_SOURCE_UNAVAILABLE;
        if (ready() && !load(&state.bypass) && !load(&state.lost) &&
            load(&state.visible) && owner() == select_root && back()) {
            ok = avh_source_select(select_target);
        }
        if (enter()) {
            state.selecting = 0;
            if (ok == AVH_SOURCE_DISPATCHED) {
                state.return_home = 1;
                store(&state.visible, 0);
                if (!load(&state.disabled) && load(&state.focus)) {
                    if (owner() != select_root || !back()) {
                        store(&state.lost, 0);
                        invalidate();
                        release();
                    } else {
                        store(&state.lost, 1);
                    }
                }
            } else if (!load(&state.disabled) && !load(&state.bypass) &&
                       !load(&state.lost) && load(&state.focus) &&
                       load(&state.visible) && owner() == select_root && back()) {
                state.want_query = 1;
                sync_source_feedback(stock_tick(), select_root);
            }
            leave();
        } else {
            state.selecting = 0;
        }
    }
    return result;
}

/* The stock 16-byte message already includes the compact panel's +20 X
 * correction. Forward hardware keys, timers, calls and all service messages. */
uint32_t avh_dispatch(uint32_t ctx, const struct event *msg) {
    if (ctx || !msg || msg->target || msg->kind > 2 || !reserved())
        return stock_dispatch(ctx, msg);
    uint32_t kind = msg->kind;
    uint32_t now = stock_tick();
    if (state.claimed && now - state.claimed_ms > 3000)
        state.claimed = 0;
    /* Stock sends kind==0 for both initial press and repeated drag samples.
     * Any sample while claimed belongs to the active Material gesture. */
    int continuation = state.claimed != 0;
    if (kind == 1)
        state.claimed = 0;
    if (load(&state.disabled))
        return continuation ? 0 : stock_dispatch(ctx, msg);
    uint32_t root = owner();
    uint32_t focus = load(&state.focus);
    uint32_t sroot = load(&state.root);
    int visible = load(&state.visible);
    int ours = root && root == sroot && focus && visible && !load(&state.lost) &&
               !load(&state.bypass);
    if (!continuation && kind == 0) {
        state.claimed = ours;
        if (ours)
            state.claimed_ms = now;
    }
    if (ours) {
        if (continuation && kind != 1)
            state.claimed_ms = now;
        /* Copy the event before Pioneer frees it. A display flip can sleep
         * until vertical blank, so drain these on the next free UI pass. */
        if (state.queued < CONTACTS) {
            unsigned i = state.queued++;
            state.contacts[i].message = *msg;
            state.contacts[i].ms = now;
        } else {
            store(&state.visible, 0);
            store(&state.lost, 1);
        }
        return 0;
    }
    if (focus && root != sroot) {
        store(&state.visible, 0);
        store(&state.lost, 1);
    }
    if (continuation) {
        if (focus)
            store(&state.cancel, 1);
        return 0;
    }
    /* Keep Pioneer for this boot on deliberate touch while its own Home is
     * visible before a real visible Material grant (or after focus release).
     * Avoid permanent bypass on transient contention after a visible grant. */
    if (root && kind == 0 && !visible && (!focus || !load(&state.ever_visible)))
        store(&state.bypass, 1);
    return stock_dispatch(ctx, msg);
}

#include "present.h"
