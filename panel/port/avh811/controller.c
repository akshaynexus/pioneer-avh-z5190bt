/* Cooperative Home application for the CVJ2791-G controller.
 * This is an experimental, image-specific board binding. No bootloader,
 * flash, interrupt, watchdog, GPIO, LCD clock or backlight register writes.
 * Absolute function addresses live in controller.ld. */
#include "../material_home.h"
#include "bridge.h"
#include "light.h"
#include "clock.h"
#include "sound.h"
#if !defined(AVH_SOUND_SEED_API) || AVH_SOUND_SEED_API != 1
#error "panel/port/avh811/sound.h must define AVH_SOUND_SEED_API == 1"
#endif
#include "sources.h"
#include "alignment.h"
#include "art.h"

/* CVJ2791-G crossover screen, AVH 0x343904..0x343918. These read-only
 * getters populate switch bytes +0xe and +0x1e. The screen disables the
 * cutoff controls when the value is 1 (0x341844 and 0x3418b0). Unknown
 * readings must never permit another high-pass ahead of the speaker DSP. */
extern uint32_t stock_hp_front(void);
extern uint32_t stock_hp_rear(void);
static int music_full_range(void) {
    return stock_speaker_mode() == AVH_MODE_STANDARD &&
           stock_rear_out() == AVH_REAR_OUT_FULL && stock_sub_enabled() == 1 &&
           stock_hp_front() == 1 && stock_hp_rear() == 1;
}
#ifdef AVH_VM_DISPLAY
#include "vm_media.h"
#define VM_MEDIA ((const struct vm_media *)VM_MEDIA_BASE)
#endif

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
    FAST_GRACE_MS = 250,
    /* Recovery: keep a finger on Pioneer Home this long before Material's
     * first frame to keep Pioneer for the boot. Held touches repeat every
     * 125 ms. A longer gap means the release was lost. */
    RECOVERY_HOLD_MS = 3000,
    TOUCH_GAP_MS = 500,
    /* Pioneer opens its own source screen once a switch completes. Go back to
     * Home from it, see keep_home(). */
    HOME_RETRY_MS = 500,
    HOME_TRIES = 4,
    HOME_ARMED_MS = 10000,
    RESTORE_GRACE_MS = 50,
    WAIT_NOTE_MS = 3000,
    WAIT_NOTES_MAX = 16,
    RETURN_TO_HOME = 1u,
    RETURN_FAST_REENTRY = 2u,
    RETURN_RESTORED = 4u,
    PRESENT_TIMEOUT_MS = 3000,
    LIGHT_POLL_MS = 250,
    LIGHT_MAX_RETRIES = 4,
    CLOCK_POLL_MS = 1000,
    SOURCE_POLL_MS = 100,
    VOLUME_POLL_MS = 50,
    VOLUME_HUD_MS = 1200,
    EXPORT_COOLDOWN_MS = 10000,
    TELEMETRY_POLL_MS = 1000,
    ANIM_POLL_MS = 10, /* below the 17 ms UI tick, so no tick is skipped */
    IDLE_SPINS = 64,
    PILL_SPINS = 100000,
    PILL_WAIT_MS = 30,
    CURRENT_TASK = 0xa0d91140u,
    STOCK_DRAW_PENDING = 0xa00096e4u,
    REDRAW_INHIBIT = 0xa018b194u,
    /* Verified stock 8.11 Home expanded AV source menu flags:
     * 0xa0585d5c flips 1 on AV open and 0 on AV close; 0xa05326e0 is the
     * expanded AV grid widget alpha (0x00 hidden, 0xff visible — stays 0xff
     * even after visiting Settings and returning to Home). */
    STOCK_AV_MENU_OPEN = 0xa0585d5cu,
    STOCK_AV_MENU_ALPHA = 0xa05326e0u
};
/* Touchscreen Material UI return button inside Pioneer's expanded AV menu,
 * bottom row directly left of Pioneer's AV collapse button (589..697). */
enum {
    PILL_X = 462,
    PILL_Y = 368,
    PILL_W = 114,
    PILL_H = 88,
    PILL_R = 18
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
extern uint32_t stock_master_vol(void);
extern uint32_t stock_main_mute(void);
extern const uint8_t *stock_fw_version_buf(void);
extern void stock_settings_depth_set(uint32_t depth);
extern void stock_settings_page_set(uint32_t page);
extern void stock_settings_push(uint32_t page);
extern const uint8_t *stock_mecha_version(void);
extern void stock_bt_paired_list(uint8_t *list);
extern uint32_t stock_bt_active_slot(void);
extern const uint8_t *stock_bt_info_bank(void);
extern uint32_t stock_bt_autoconn(void);
extern uint32_t stock_bt_visibility(void);
extern uint32_t stock_bt_autoanswer(void);
extern uint32_t stock_bt_hfp_slot(void);
extern uint32_t stock_bt_hfp_state(void);
extern uint32_t stock_bt_call_slot(void);
extern uint32_t stock_bt_other_call(void);
extern uint32_t stock_bt_other_hfp(void);
extern int stock_bt_answer(void);
extern int stock_bt_hangup(void);
extern uint32_t stock_bt_ready(void);
extern uint32_t stock_bt_busy1(void);
extern uint32_t stock_bt_busy2(void);
extern uint32_t stock_bt_del_ready(void);
extern uint32_t stock_bt_connect_busy(void);
extern int stock_bt_connect(uint32_t slot, uint32_t service);
extern int stock_bt_disconnect(uint32_t slot, uint32_t service);
extern int stock_bt_delete(uint32_t slot);
extern int stock_bt_cmd(uint32_t cmd, uint32_t argbyte);
extern int stock_bt_clear_mem(void);
extern uint32_t stock_smartphone_mode(void);
extern void stock_smartphone_mode_set(uint32_t mode);
extern uint32_t stock_usb_mtp_mode(void);
extern void stock_usb_mtp_set(uint32_t mode);
extern uint32_t stock_carplay_audio_req(void);
extern const uint8_t *stock_carplay_dev_id(void);
extern uint32_t stock_aap_media_focus(void);
extern uint32_t stock_aap_nav_audio(void);
extern uint32_t stock_aap_video_focus(void);
extern const uint8_t *stock_aap_media_title(void);
extern uint32_t stock_aap_call_active(void);
extern void stock_bt_select_device(uint32_t slot, uint32_t connect);
extern void stock_bt_audio_set(uint32_t mode);
extern uint32_t stock_bt_audio_server(uint32_t enabled);
extern void stock_bt_open_menu(uint32_t menu);
extern void stock_phone_open(uint32_t mode, uint32_t param);
extern uint32_t stock_aux_setting(void);
extern uint32_t stock_cam_setting(void);
extern uint32_t stock_cam_polarity(void);
extern uint32_t stock_cam_signal(void);
extern uint32_t stock_cam_signal_saved(void);
extern void stock_cam_signal_set(uint32_t format);
extern void stock_aux_set(uint32_t mode);
extern uint32_t stock_cam_cmd(uint32_t cmd, uint32_t arg);
extern uint32_t stock_cam_guides(void);
extern void stock_cam_guides_set(uint32_t mode);
extern uint32_t stock_cam_mode(void);
extern uint32_t stock_cam_allowed(void);
extern void stock_cam_prepare(void);
extern void stock_cam_manual(void);
extern void stock_cam_start(void);
extern uint32_t stock_isc_send(uint32_t service, uint32_t op, uint32_t length,
                               const uint8_t *data, uint32_t callback);
extern void stock_constructor(void);
extern void *stock_morecore(uint32_t);
extern uint32_t stock_dispatch(uint32_t, const struct event *);
extern uint32_t stock_drain(void);
extern uint32_t stock_tick(void);
extern uint32_t stock_window(void);
extern void stock_invalidate(uint16_t *);
extern uint32_t stock_present(const void *);
/* 0x20327b7c: lock the graphics layer, compose, present and unlock. */
extern uint32_t stock_gfx_flush(void);
extern uint32_t __data_start[], __data_end[], __data_load[], __zero_start[], __zero_end[];
extern volatile uint32_t __stack_floor[];
extern uint32_t __stack_top[];
extern int32_t avh_call(int32_t (*fn)(void *), void *argument);
extern int32_t material_native_start(uint8_t *, size_t, uint32_t);
extern uint8_t *material_native_pixels(uint32_t, uint32_t);
/* Returns and clears the areas drawn since the previous call. */
enum { DIRTY_RECTS = 3 };
extern int32_t material_native_dirty(uint32_t, uint32_t, uint16_t out[DIRTY_RECTS][4]);
/* Returns 1 if the NEON pixel loops may run in this task and turns them on. */
extern int32_t material_native_simd(void);
extern int32_t material_native_display_report(uint32_t focus, uint32_t backlight, uint32_t limit);
extern int32_t material_native_anim(uint32_t focus, uint32_t ms);

static inline uint32_t word(uintptr_t a) { return *(volatile const uint32_t *)a; }
static inline uint8_t byte(uintptr_t a) { return *(volatile const uint8_t *)a; }
static inline uint32_t load(const uint32_t *v) { return __atomic_load_n(v, __ATOMIC_ACQUIRE); }
static inline void store(uint32_t *v, uint32_t x) { __atomic_store_n(v, x, __ATOMIC_RELEASE); }

/* One frame shared under an exclusive, non-blocking lease. Only task 31
 * owns the input queue. An in-progress display flip never needs to wait
 * for a UI event or a new allocation. Keep the first 24 words and existing
 * offsets through the touch queue stable. */
enum { CONTACTS = 8, LOG_CAP = 4 };
struct log_entry {
    uint32_t ms, value;
    uint8_t tag, a, b;
};
enum { AVH_ACT_BT_DIAL = 63 }; /* Private dispatch only. Never queue or log. */
static int dial_page(void);
struct native_action {
    uint32_t op;
    int32_t a, b;
    uint8_t number[33];
};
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
    uint32_t pioneer_mode, pioneer_left_home, want_transport, transport_cmd, transport_arg;
    uint32_t vol_last_packed, telemetry_ms, osd_active, volume_ms, last_fb_detail;
    uint32_t transport_source, transport_session;
    uint8_t log_head, log_count, last_bt, telemetry_valid;
    uint32_t initial_grant_shown;
    struct log_entry logs[LOG_CAP];
    uint32_t export_ms, volume_hud_ms;
    uint8_t export_sent, volume_key;
    uint8_t dap_seq;
    uint8_t pioneer_pill_down;
    uint8_t anim_active;
    uint8_t anim_armed;
    uint8_t realtime_frames;
    uint8_t telemetry_front, telemetry_ext, pioneer_pill_cancel;
    uint8_t last_fb_front, transport_front;
    uint32_t pioneer_pill_ms;
    uint32_t anim_ms;
    uint32_t last_drain_ms;
    /* Diagnostic history only. None of these grant or withhold ownership. */
    uint32_t noted_key, noted_key_ms, noted_window, noted_wheel, noted_wheel_ms;
    uint32_t button_retry_ms, frames_ms, frame_copy_ms, frame_draw_ms;
    uint8_t button_result, button_noted, button_tries, frames, frame_worst;
    /* Split copy telemetry, see AVH_LOG_COPY in bridge.h. */
    uint8_t frame_direct, frame_exchanged;
    uint32_t frame_put_ms, frame_wait_ms, frame_tiles;
    /* Offset from Pioneer's Device framebuffer window to the write-combining
     * one, or 0 when fb_map_wc() left the page table alone. */
    uint32_t fb_off;
#ifdef AVH_VM_DISPLAY
    uint32_t vm_seq, vm_session, vm_item, vm_art;
#endif
    /* Task 31 only. Never retain raw registration records or publish their digest. */
    uint64_t bt_fingerprint;
    uint8_t bt_generation, bt_occupied, bt_audio, bt_hands_free;
    uint8_t last_fb_bt_generation, transport_bt_generation;
    uint32_t call_route, call_serial, call_gap;
    /* Last accepted DAP2 request. Task 31 may withdraw conflicting stages
     * while stock owns the screen, never start one outside a Material grant. */
    uint32_t music_bits, music_pair, music_checked;
    uint32_t transport_radio_item;
    uint32_t radio_press_operation;
    uint32_t radio_settings_contact;
    uint32_t guide_sample, guide_before, guide_since;
    uint8_t guide_revision, guide_wait;
    uint8_t input_contact, mix_contact, disc_contact;
    uint16_t mix_pending, mix_edited;
    uint32_t mix_sent;
    uint32_t usb_level_contact;
    /* Only the synchronous callback on the requesting task can consume
     * flush_dst. An ordinary presenter on another task must ignore it. */
    uint32_t flush_task;
    uintptr_t flush_dst;
    uint8_t drawn;
    uint32_t dial_route, dial_epoch;
    uint32_t pair_phase, pair_serial, pair_code, pair_since, pair_shown, pair_dirty;
    uint32_t last_fb_caps;
    uint32_t direction_ms, wheel_capture;
    uint8_t claimed_directions, direction_transport;
    /* Touches on Pioneer Home before the first Material frame. */
    uint32_t early_since, early_last;
    uint8_t early_down, deferred;
    /* Task 31 only, see keep_home(). */
    uint8_t av_explicit, av_armed, home_tries;
    uint32_t av_armed_ms, home_ms;
    /* Diagnostic history only, see note_wait(). */
    uint8_t wait_reason, wait_noted, wait_notes;
    uint32_t wait_since;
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

/* Overlay log only, see linux_link.h. avh_diag.h lists the reasons. */
enum { LINK_TAG_LIGHT_ERROR = 17, LINK_TAG_OFF = 23, LINK_TAG_WAIT = 24, LINK_TAG_HOME = 25 };
enum { OFF_HOLD = 1, OFF_MEMORY, OFF_GUARD, OFF_REQUEST, OFF_PRESENT };
enum { WAIT_NONE, WAIT_TOUCH, WAIT_OWNER, WAIT_DISPLAY, WAIT_REDRAW, WAIT_CALL, WAIT_PRIORITY };
static void linux_link_note(uint8_t tag, uint8_t a, uint8_t b, uint32_t value);
static void linux_link_retired(uint8_t reason, uint32_t value);

/* Task 31 only. Retain events across suspend until Rust has a live grant. */
static void log_event(uint32_t ms, uint8_t tag, uint8_t a, uint8_t b, uint32_t value) {
    unsigned slot = (state.log_head + state.log_count) % LOG_CAP;
    state.logs[slot] = (struct log_entry){ms, value, tag, a, b};
    if (state.log_count < LOG_CAP)
        ++state.log_count;
    else
        state.log_head = (state.log_head + 1) % LOG_CAP;
    linux_link_note(tag, a, b, value);
}

/* Pioneer's 0xa9... framebuffer window is Device memory, so every pixel is a
 * separate bus write. Map the same DRAM once more as Normal Non-cacheable at
 * 0xb1a00000, where the CPU may merge writes into bursts.
 *
 * The boot table at 0x2010022c lists {VA, PA, attributes}. The loop at
 * 0x20100200 stores PA | attributes for each MiB, and uses attributes 0 from
 * 0xb0000000 up. An unused entry is thus its own address, a fault, not 0.
 * 0x12002 (the 0xa8... window) is TEX=2 C=0 B=0: Device. TTBR0 is 0xa0000000
 * with non-cacheable walks. DACR is all ones, so stock entries omit AP.
 *
 * 0x1c12 is a section with TEX=1 C=0 B=0, AP=3 and XN. S stays clear: an
 * outer cache can look up Shareable non-cacheable accesses. The presenter
 * only ever writes here and reads pixels back through the stock window.
 * Runs before the kernel starts. Any surprise keeps the stock window. */
enum { FB_WC_OFFSET = 0x08000000, FB_SECTIONS = 4 };
static void fb_map_wc(void) {
    uint32_t sctlr, ttbr, ttbcr;
    __asm__ volatile("mrc p15, 0, %0, c1, c0, 0" : "=r"(sctlr));
    __asm__ volatile("mrc p15, 0, %0, c2, c0, 0" : "=r"(ttbr));
    __asm__ volatile("mrc p15, 0, %0, c2, c0, 2" : "=r"(ttbcr));
    /* MMU on, no TEX remapping, no access flag, one short-format table. */
    if (!(sctlr & 1u) || (sctlr & (3u << 28)) || ttbcr || ttbr != 0xa0000000u)
        return;
    volatile uint32_t *table = (volatile uint32_t *)0xa8000000u;
    for (uint32_t i = 0; i < FB_SECTIONS; ++i)
        if (table[0xa9au + i] != (0xa1a12002u + (i << 20)) ||
            table[0xb1au + i] != (0xb1a00000u + (i << 20)))
            return;
    for (uint32_t i = 0; i < FB_SECTIONS; ++i)
        table[0xb1au + i] = 0xa1a01c12u + (i << 20);
    __asm__ volatile("dsb sy\n\t"
                     "mcr p15, 0, %0, c8, c7, 0\n\t" /* TLBIALL */
                     "dsb sy\n\t"
                     "isb sy" :: "r"(0) : "memory");
    state.fb_off = FB_WC_OFFSET;
}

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
    fb_map_wc();
    log_event(0, AVH_LOG_BOOT, 0, 0, RESERVED_END);
    store(&state.cookie, COOKIE);
}

/* Task 30 must not call status services. Read the fixed bytes used by
 * 0x20392ee4 (screen.back_camera), 0x20392e70 (screen.rear_view) and
 * 0x20425fa4 (Camera View). Each reports ON as 1.
 * Pioneer's own 0x2051510c checks ON before window 16 even exists. */
static int camera_priority(void) {
    return byte(0xa0403ade) == 1 || byte(0xa0403adf) == 1 || byte(0xa0515ef6) == 1;
}

/* Both the logical stack (including sub-windows per 0x325f14) and the actual
 * top-level window must say Home. Service mode, inhibited redraw, a different
 * root or any popup/sub-window yields. */
static uint32_t owner(void) {
    if (stock_window() != HOME_ID || word(REDRAW_INHIBIT) || camera_priority())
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

static uint32_t avh_vol_osd_flags(void) {
    uint32_t volume = byte(0xa0557b60) && word(0xa0557b70);
    uint32_t mute = byte(0xa0557b50) && word(0xa0557b54);
    return volume | (mute << 1);
}

/* A verified OSD may retain an existing grant, never create one. Check all
 * logical windows above Home and every graphics object above its saved root. */
static uint32_t owner_continuity(uint32_t *osd_out) {
    uint32_t root = owner();
    if (osd_out) *osd_out = 0;
    if (root) return root;
    root = load(&state.root);
    if (!load(&state.focus) || !load(&state.ever_visible) || !root ||
        word(REDRAW_INHIBIT) || word(0xa0530834) != root)
        return 0;
    uint32_t osd = avh_vol_osd_flags();
    if (!osd || camera_priority()) return 0;
    uint32_t top = stock_window();
    if (top != HOME_ID && !(top == 31 && (osd & 1)) && !(top == 24 && (osd & 2)))
        return 0;
    for (unsigned cat = 7; cat <= 21; ++cat) {
        unsigned n = byte(0xa0515910 + cat);
        if (n > 4 || (cat == 7 && !n) || (cat != 7 && cat != 15 && n))
            return 0;
        for (unsigned i = cat == 7 ? n - 1 : 0; i < n; ++i) {
            uintptr_t entry = 0xa0515910 + 64 * cat + 16 * i;
            uint32_t win = word(entry + 0x44);
            if (byte(entry + 0x48)) return 0;
            if (cat == 7 ? win != HOME_ID :
                !((win == 31 && (osd & 1)) || (win == 24 && (osd & 2))))
                return 0;
        }
    }
    uint32_t count = word(0xa018b2ac);
    if (count > 32) return 0;
    while (count) {
        uint32_t object = word(0xa018b228 + 4 * count--);
        if (object == root) {
            /* A short OSD can come and go between Task 31 drains. */
            if (load(&state.pressed)) store(&state.cancel, 1);
            if (osd_out) *osd_out = osd;
            return root;
        }
        if (!object || !(((osd & 1) && object == word(0xa0557b70)) ||
                         ((osd & 2) && object == word(0xa0557b54))))
            return 0;
    }
    return 0;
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
static void catalog_reset(void);
static void catalog_poll(uint32_t now);

static void deactivate_services(void) {
    catalog_reset();
    state.sound_blocked = 0;
    avh_sound_cancel();
    state.light_armed = 0;
    state.light_dirty = 0;
    state.light_retries = 0;
    state.light_sampled = 0;
    state.clock_sampled = 0;
    state.want_select = 0;
    state.select_source = 0;
    state.want_transport = 0;
    state.vol_last_packed = 0;
    state.volume_key = 0;
    state.osd_active = 0;
    state.telemetry_valid = 0;
    state.guide_sample = 0;
    state.call_route = 0;
    state.dial_route = 0;
    state.want_query = 0;
    state.proj_packed = 0;
    state.source_sampled = 0;
    store(&state.wheel_capture, 0);
    state.last_fb_caps = 0;
    state.last_fb_session = 0;
    state.last_fb_front = 0;
    state.last_fb_bt_generation = 0;
    state.last_fb_source = 0;
    state.last_fb_state = 0;
    state.last_fb_item = 0;
    avh_art_request.code = 0;
    if (state.light.active && owner() && back())
        avh_light_restore_stock(&state.light);
    avh_light_reset(&state.light);
}
/* A contact can encode a keypad digit. Wipe both consumed and discarded
 * events while Task 31 still owns the queue. */
static void clear_contacts(void) {
    if (!state.queued) return;
    for (unsigned i = 0; i < CONTACTS; ++i) {
        volatile struct event *m = &state.contacts[i].message;
        m->kind = m->target = 0;
        m->x = m->y = 0;
        state.contacts[i].ms = 0;
    }
    state.queued = 0;
}

static void abandon(uint8_t reason, uint32_t value) {
    if (!load(&state.disabled))
        linux_link_retired(reason, value);
    clear_contacts();
    uint32_t defer_inval = load(&state.tainted) && word(REDRAW_INHIBIT);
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
    state.pioneer_pill_down = 0;
    state.anim_active = 0;
    state.anim_armed = 0;
    state.realtime_frames = 0;
    state.last_drain_ms = 0;
    deactivate_services();
    if (!word(REDRAW_INHIBIT))
        invalidate();
}

/* vol_get() for the shared service 16 frames. */
#include "../../../linux-dap/avh_phone_volume.h"
#include "prefs.h"

struct request {
    uint32_t op, ms, value, local;
    const void *payload;
    uint16_t x, y;
};
enum {
    OPEN = 100,
    HIDE = 101,
    CLOCK = 102,
    REPORT = 103,
    PLAYBACK = 104,
    PROJECTION = 105,
    SEED = 106,
    VOLUME, TELEMETRY, FLUSH_LOG, TAKE_ACTION, ANIM, CATALOG, PREFS, ART, BT_ART
};
/* One Bluetooth cover step, see bt_art.h. The result comes back here: a
 * rejected chunk or a stale track must not retire the UI. */
struct bt_art_job {
    uint32_t show;
    const uint8_t *data;
    int32_t rc;
};
static int bt_art_receive(const uint8_t *msg);
#define AVH_ART_RECEIVE(msg) bt_art_receive(msg)
static int32_t bt_art_push(const struct bt_art_job *job);
/* Capture the route behind the displayed controls. USB and Disc share
 * one Material source, and two phones can supply identical track text. */
static void queue_transport(uint32_t source, uint32_t session, uint32_t cmd,
                            uint32_t arg, uint32_t item) {
    state.want_transport = 1;
    state.direction_transport = 0;
    state.transport_front = state.last_fb_front;
    state.transport_bt_generation = state.last_fb_bt_generation;
    state.transport_source = source;
    state.transport_session = session;
    state.transport_radio_item = item;
    state.transport_cmd = cmd;
    state.transport_arg = arg;
}

/* All Rust entry points run on a dedicated stack. A panic permanently
 * retires this UI instance and returns to the original controller task. */
static void present_damage(const uint16_t rects[DIRTY_RECTS][4]);
static void present_damage_all(void);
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
            material_native_simd();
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
        (void)prefs_apply(); /* Resume paints whatever has arrived. */
        flags = material_resume();
        if (flags >= 0 && (state.return_home & RETURN_TO_HOME)) {
            struct material_info tmp;
            if (material_status(&tmp, sizeof tmp) || !tmp.focus)
                return MATERIAL_STATE;
            int32_t hflags = material_event(tmp.focus, MATERIAL_HOME, 0, 0, r->ms);
            if (hflags < 0)
                return hflags;
            flags |= hflags;
        }
        if (flags >= 0) state.return_home = 0;
    } else if (r->op == PREFS) {
        flags = prefs_apply();
        if (!load(&state.focus))
            return flags; /* Hidden: no frame or grant to publish. */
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
        if (!r->payload)
            return MATERIAL_INVALID;
        const struct material_now_with_album *track = r->payload;
        flags = material_playback(load(&state.focus), &track->now,
                                  track->now.source == MATERIAL_BLUETOOTH
                                      ? sizeof *track : sizeof track->now);
#ifdef AVH_VM_DISPLAY
        if (flags >= 0 && r->value) {
            const struct material_now *fb = &track->now;
            int32_t art = material_cover(load(&state.focus), fb->session, fb->item,
                                         VM_MEDIA->blocks, VM_MEDIA->art_len);
            if (art < 0) return art;
            flags |= art;
            if (state.anim_armed && (art & MATERIAL_FRAME))
                state.anim_active = 1;
        }
#endif
        if (flags == MATERIAL_STALE)
            return 0;
    } else if (r->op == PROJECTION) {
        flags = material_projection((uint8_t)(r->value & 0xffu),
                                    (uint8_t)((r->value >> 8) & 0xffu),
                                    (uint8_t)((r->value >> 16) & 0xffu),
                                    (uint8_t)((r->value >> 24) & 0xffu));
    } else if (r->op == SEED) {
        if (!r->payload)
            return MATERIAL_INVALID;
        flags = avh_sound_seed(r->payload);
    } else if (r->op == ART) {
        const struct avh_art_job *job = r->payload;
        flags = material_native_cover(load(&state.focus), job->session, job->item, job->slot,
                                      job->bytes, job->event);
        if (flags == MATERIAL_STALE)
            return 0;
        if (state.anim_armed && flags >= 0 && (flags & MATERIAL_FRAME))
            state.anim_active = 1;
    } else if (r->op == BT_ART) {
        struct bt_art_job *job = (struct bt_art_job *)r->payload;
        job->rc = bt_art_push(job);
        if (!job->show || job->rc < 0)
            return 0;
        flags = job->rc;
        if (state.anim_armed && (flags & MATERIAL_FRAME))
            state.anim_active = 1;
    } else if (r->op == VOLUME) {
        flags = material_native_volume(load(&state.focus), (uint8_t)r->value,
                                       (uint8_t)(r->value >> 8), (uint8_t)(r->value >> 16));
    } else if (r->op == CATALOG) {
        flags = material_native_catalog(load(&state.focus), r->payload, sizeof(struct avh_catalog));
    } else if (r->op == TELEMETRY) {
        flags = material_native_telemetry(load(&state.focus), r->payload, sizeof(struct avh_telemetry));
    } else if (r->op == FLUSH_LOG) {
        flags = 0;
        while (state.log_count) {
            const struct log_entry *e = &state.logs[state.log_head];
            int32_t rc = material_native_log(e->ms, e->tag, e->a, e->b, e->value);
            if (rc < 0) return rc;
            flags |= rc;
            state.log_head = (state.log_head + 1) % LOG_CAP;
            --state.log_count;
        }
    } else if (r->op == ANIM) {
        int32_t rc = material_native_anim(load(&state.focus), r->ms);
        if (rc < 0)
            return rc;
        state.anim_active = (rc == 1);
        flags = rc ? MATERIAL_FRAME : 0;
    } else if (r->op == TAKE_ACTION) {
        struct native_action *a = (struct native_action *)r->payload;
        if (dial_page()) {
            int32_t key = material_native_dial_take(load(&state.focus), a->number, sizeof a->number);
            if (key < 0) return key;
            if (key) {
                a->op = AVH_ACT_BT_DIAL;
                a->a = key;
                return 0;
            }
        }
        int32_t rc = material_native_action_take(load(&state.focus), &a->op, &a->a, &a->b);
        return rc < 0 ? rc : 0; /* A dequeued action is not a frame. */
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
    /* The animation clock can advance without changing a pixel at the
     * end of an easing curve. Keep ticking without requesting a second
     * stock flip for the same generation. */
    if (r->op == ANIM && s.frame == state.frame && s.focus == load(&state.focus))
        flags &= ~MATERIAL_FRAME;
    store(&state.focus, s.focus);
    state.frame = s.frame;
    state.peak = material_heap_peak();
    /* Listen only on the Material wheel screens. Changing menus invalidates
     * the ID so a later visit cannot offer yesterday's button. */
    if (s.page != MATERIAL_PAGE_SETTINGS || (s.detail != 54 && s.detail != 62))
        store(&state.wheel_capture, 0);
    else if (!load(&state.wheel_capture))
        store(&state.wheel_capture, 1);
    state.page = s.page;
    state.detail = s.detail;
    if (s.revision != state.revision || !pf.have)
        prefs_capture();
    state.revision = s.revision;
    state.sound_revision = s.sound_revision;
    state.brightness = s.brightness;
    state.source = s.source;
    state.session = s.session;
    /* OPEN and an externally changed front source can both start a session.
     * Query it on the first safe UI pass, even if telemetry queued a frame. */
    if (flags & MATERIAL_QUERY)
        state.want_query = 1;
    if (flags & MATERIAL_TRANSPORT) {
        queue_transport(s.source, s.session, s.transport, s.argument, s.item);
        /* Use the releasing gesture's item even if feedback advances before
         * dispatch. A transient interruption invalidates the entire hold. */
        if (s.source == MATERIAL_RADIO && r->op == MATERIAL_UP &&
            state.radio_press_operation != (s.transport == MATERIAL_CANCEL_BEST_STATIONS ? 2u : 0u))
            state.transport_radio_item = 0;
    }
    if (avh_sound_capture(s.revision, s.sound_revision) < 0)
        avh_sound_cancel();
    uint16_t dirty[DIRTY_RECTS][4];
    if (material_native_dirty(s.focus, s.frame, dirty))
        present_damage_all();
    else
        present_damage(dirty);
    state.pixels = material_native_pixels(s.focus, s.frame);
    return state.pixels == state.arena ? flags : MATERIAL_STATE;
}
static void enter_pioneer_mode(uint32_t now);
static int32_t run_request(const struct request *r) {
    if (*__stack_floor != GUARD) {
        abandon(OFF_GUARD, r->op);
        return MATERIAL_STATE;
    }
    uint32_t began = stock_tick();
    int32_t result = avh_call(application, (void *)r);
    state.frame_draw_ms += stock_tick() - began;
    if (*__stack_floor != GUARD || result < 0) {
        if (*__stack_floor != GUARD)
            abandon(OFF_GUARD, r->op);
        else
            abandon(OFF_REQUEST, r->op << 16 | ((uint32_t)-result & 0xffffu));
        return MATERIAL_STATE;
    }
    if (result & MATERIAL_FACTORY) {
        enter_pioneer_mode(r->ms);
        return result;
    }
    if (result & MATERIAL_FRAME) {
        if (!state.pending) {
            state.since = r->ms;
            state.pending_report_only = (r->op == REPORT || r->op == ANIM);
        } else if (r->op != REPORT && r->op != ANIM) {
            state.pending_report_only = 0;
        }
        state.pending = 1;
#ifndef AVH_VM_DISPLAY
        state.drawn = 1;
#endif
    }
    return result;
}
static int32_t issue(uint32_t op, uint32_t ms, uint32_t value, const void *payload,
                     uint16_t x, uint16_t y) {
    struct request r = {op, ms, value, 0, payload, x, y};
    return run_request(&r);
}
static int32_t issue_open(uint32_t ms, uint32_t lights, uint32_t local) {
    struct request r = {OPEN, ms, lights, local, 0, 0, 0};
    return run_request(&r);
}
static int32_t issue_clock(uint32_t ms, uint32_t local, uint32_t lights) {
    struct request r = {CLOCK, ms, lights, local, 0, 0, 0};
    return run_request(&r);
}
static int32_t issue_seed(uint32_t ms, const struct avh_sound_seed *seed) {
    struct request r = {SEED, ms, 0, 0, seed, 0, 0};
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
    if (load(&state.focus)) {
        uint32_t now = stock_tick();
        if (state.osd_active)
            log_event(now, AVH_LOG_VOLUME_OSD, (uint8_t)state.vol_last_packed,
                      (uint8_t)(state.vol_last_packed >> 8), 0);
        log_event(now, AVH_LOG_RELEASE, state.page, state.source, load(&state.focus));
    }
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
    state.anim_active = 0;
    state.anim_armed = 0;
    state.realtime_frames = 0;
    state.last_drain_ms = 0;
    state.pixels = 0;
}

static int pioneer_av_menu_open(void) {
    return word(STOCK_AV_MENU_OPEN) == 1u && word(STOCK_AV_MENU_ALPHA) == 0xffu;
}

/* Pioneer Home is showing by choice, or because an early touch put off the
 * first automatic opening. Both offer the return button and long HOME. */
static int pioneer_return_offered(void) {
    return state.pioneer_mode || (state.deferred && !load(&state.initial_grant_shown));
}

static int pioneer_return_eligible(void) {
    return pioneer_return_offered() && !load(&state.disabled) && !load(&state.bypass) &&
           !load(&state.tainted) && !load(&state.focus) && owner() != 0;
}

static int pioneer_pill_eligible(void) {
    return pioneer_return_eligible() && pioneer_av_menu_open();
}

/* Only Task 31 may consult the source/call guards. The drawing path uses
 * pioneer_pill_eligible alone and never calls the status manager. */
static int phone_busy(void) {
    return stock_bt_hfp_state() >= 2 || stock_aap_call_active() != 0;
}

static uint32_t pioneer_return_root(void) {
    if (!pioneer_return_eligible() || !back() || phone_busy() ||
        avh_source_interrupt_blocked(stock_front_source()))
        return 0;
    return owner();
}

static uint32_t pioneer_pill_root(void) {
    return pioneer_av_menu_open() ? pioneer_return_root() : 0;
}

static void return_from_pioneer(uint32_t now, uint32_t home, uint8_t touch) {
    state.pioneer_mode = 0;
    /* If HOME wins a race with a held pill, still consume that touch's UP. */
    state.pioneer_pill_cancel = 1;
    /* A first opening already starts on Home. */
    state.return_home = state.started ? RETURN_TO_HOME : 0;
    state.tracking = 1;
    store(&state.root, home);
    state.origin = now - STOCK_GRACE_MS;
    log_event(now, AVH_LOG_PIONEER_RETURN, state.pioneer_left_home, touch, home);
    state.pioneer_left_home = 0;
}

static void enter_pioneer_mode(uint32_t now) {
    state.pioneer_mode = 1;
    state.pioneer_left_home = 0;
    state.pioneer_pill_down = 0;
    state.return_home = 0;
    state.av_armed = state.home_tries = 0;
    state.button_result = state.button_noted = state.button_tries = 0;
    release();
    invalidate();
    log_event(now, AVH_LOG_PIONEER_ENTER, 0, 0, 0);
}

/* Preserve the page and any explicit handoff destination. Only a grant
 * that reached scanout qualifies for the shorter stable-Home interval. */
static void release_interrupted(void) {
    if (load(&state.focus) && load(&state.ever_visible) && !state.pioneer_mode && !load(&state.bypass))
        state.return_home |= RETURN_FAST_REENTRY;
    release();
}

static void cancel_contact(uint32_t now) {
    store(&state.cancel, 0);
    state.ignoring = state.claimed;
    state.ignore_ms = now;
    if (load(&state.pressed)) {
        store(&state.pressed, 0);
        issue(MATERIAL_CANCEL, now, 0, 0, 0, 0);
    }
}

#include "guidance.h"

static uint32_t radio_settings_route(void);
static void check_input_permission(int down);
static void check_usb_level_contact(int down);
static void check_fit_contact(int down);
static void check_wheel_contact(int down);

/* A contact may target the idle tuner or the current BSM scan. Keep an
 * interruption sticky even if the route is restored before release. */
static void check_radio_permission(void) {
    if (state.radio_settings_contact && state.radio_settings_contact != UINT32_MAX &&
        state.radio_settings_contact != radio_settings_route())
        state.radio_settings_contact = UINT32_MAX;
    if (state.radio_press_operation != UINT32_MAX &&
        (state.source != MATERIAL_RADIO || !avh_radio_route_live() ||
         avh_radio_operation() != state.radio_press_operation))
        state.radio_press_operation = UINT32_MAX;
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
            if (ms - now <= 3000 && owner_continuity(0) == root && back()) {
                cancel_contact(ms);
                return;
            }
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
                if (op == MATERIAL_DOWN) {
                    state.radio_press_operation = state.source == MATERIAL_RADIO ?
                                                  avh_radio_operation() : UINT32_MAX;
                    state.radio_settings_contact = state.page == MATERIAL_PAGE_SETTINGS ||
                                                   state.page == MATERIAL_PAGE_PLAYER ?
                                                   radio_settings_route() : 0;
                }
                check_radio_permission();
                check_guidance_permission();
                check_input_permission(op == MATERIAL_DOWN);
                check_usb_level_contact(op == MATERIAL_DOWN);
                check_fit_contact(op == MATERIAL_DOWN);
                check_wheel_contact(op == MATERIAL_DOWN);
                if (op == MATERIAL_UP)
                    check_sound_permission();
                store(&state.pressed, op != MATERIAL_UP);
                state.last = now;
                int32_t flags = issue(op, now, 0, 0, (uint16_t)msg->x, (uint16_t)msg->y);
                if (flags < 0 || (flags & MATERIAL_FACTORY))
                    return;
                if (state.anim_armed && op == MATERIAL_UP && (flags & MATERIAL_FRAME)) {
                    state.anim_active = 1;
                    state.anim_ms = now;
                }
                if (flags & MATERIAL_LIGHT) {
                    state.light_armed = 1;
                    state.light_dirty = 1;
                    state.light_retries = 0;
                }
                if (flags & MATERIAL_SELECT_SOURCE) {
                    state.want_select = 1;
                    state.select_source = state.source;
                }
            }
        }
    }
}

static void apply_light_once(uint32_t now) {
    if (!state.light_armed || !state.light_dirty)
        return;
    int32_t rc = avh_light_sync(&state.light, state.brightness);
    if (rc == AVH_LIGHT_OK)
        log_event(now, AVH_LOG_LIGHT, state.light.applied_step, state.light.applied_duty, state.light.reported_limit);
    else if (rc != AVH_LIGHT_UNCHANGED)
        linux_link_note(LINK_TAG_LIGHT_ERROR, (uint8_t)rc, (uint8_t)state.light_retries, state.brightness);
    if (rc == AVH_LIGHT_OK || rc == AVH_LIGHT_UNCHANGED) {
        state.light_dirty = 0;
        state.light_retries = 0;
    } else if (rc == AVH_LIGHT_INVALID || ++state.light_retries >= LIGHT_MAX_RETRIES) {
        state.light_dirty = 0;
    }
}

/* Read-only playback and wired projection feedback on Task 31's stock stack.
 * Delivered into Rust via avh_call only when state actually changes. Kept
 * noinline so the track snapshot (352 B) stays out of avh_drain's frame. */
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
    if (src != MATERIAL_USB || !sess || sess != avh_art_request.session)
        avh_art_request.code = 0;
#ifdef AVH_VM_DISPLAY
    if (sess && src == MATERIAL_BLUETOOTH && word(VM_MEDIA_BASE)) {
        if (state.vm_session == sess && state.vm_seq == VM_MEDIA->seq)
            return;
        struct material_now_with_album fb = VM_MEDIA->track;
        fb.now.session = sess;
        uint32_t art = VM_MEDIA->art_len ? VM_MEDIA->art_revision : 0;
        int changed = art != state.vm_art ||
                      (art && (state.vm_session != sess || state.vm_item != fb.now.item));
        if (issue(PLAYBACK, now, fb.now.state && changed, &fb, 0, 0) < 0)
            return;
        state.vm_seq = VM_MEDIA->seq;
        state.vm_session = sess;
        state.vm_item = fb.now.item;
        state.vm_art = art;
        return;
    }
#endif
    if (sess != 0u && src >= MATERIAL_BLUETOOTH && src <= MATERIAL_AUX) {
        struct material_now_with_album track;
        uint32_t front = stock_front_source();
        /* A USB/Disc switch after the telemetry poll is invisible in the
         * shared source ID. Wait for the new front and its session before
         * publishing playback or changing the displayed transport target. */
        if (src == MATERIAL_USB && (front == AVH_SYS_USB || front == AVH_SYS_DISC) &&
            (!state.telemetry_valid || state.telemetry_front != front)) {
            state.want_query = 1;
            return;
        }
        if (avh_source_playback(sess, src, &track)) {
            /* A switch can land during a multi-getter track snapshot. Retry
             * on the next pass instead of caching a mixed-source item. */
            if (stock_front_source() != front || owner() != root || !back()) {
                state.want_query = 1;
                return;
            }
            /* Link the visible controls to the registration AND active
             * audio slot that supplied this playback report. A late phone
             * swap can keep both the title and the stock source identical. */
            uint8_t bt_generation = 0;
            if (src == MATERIAL_BLUETOOTH && track.now.state != MATERIAL_UNAVAILABLE) {
                if (state.bt_occupied && state.bt_audio && state.bt_audio == stock_bt_active_slot())
                    bt_generation = state.bt_generation;
                else
                    track.now.caps = track.now.modes = 0;
            }
            const struct material_now *fb = &track.now;
            uint32_t detail = avh_fnv1a_u32(2166136261u, fb->position_ms);
            detail = avh_fnv1a_u32(detail, fb->duration_ms);
            detail = avh_fnv1a_u32(detail, fb->caps);
            detail = avh_fnv1a_u32(detail, fb->modes);
            /* Late album text refreshes the display without invalidating
             * a pending play/skip command for the same track. */
            if (src == MATERIAL_BLUETOOTH)
                detail = avh_fnv1a_text(detail, track.album, sizeof track.album);
            for (unsigned i = 0; i < 6; ++i)
                detail = avh_fnv1a_u32(detail, fb->presets[i]);
            uint32_t reported_front = fb->state == MATERIAL_UNAVAILABLE ? 0 : front;
            if (bt_generation != state.last_fb_bt_generation ||
                reported_front != state.last_fb_front || detail != state.last_fb_detail ||
                sess != state.last_fb_session || src != state.last_fb_source ||
                fb->state != state.last_fb_state || fb->item != state.last_fb_item) {
                if (issue(PLAYBACK, now, 0, &track, 0, 0) < 0)
                    return;
                state.last_fb_caps = fb->caps;
                state.last_fb_detail = detail;
                state.last_fb_front = reported_front;
                state.last_fb_bt_generation = bt_generation;
                state.last_fb_session = sess;
                state.last_fb_source = src;
                state.last_fb_state = fb->state;
                state.last_fb_item = fb->item;
            }
            /* Bind an announcement to one fresh playback snapshot. Never
             * reuse an old slot just because the track or grant changed. */
            if (avh_art_request.code) {
                if (reported_front == AVH_SYS_USB && src == MATERIAL_USB &&
                    stock_usb_media_type() == 1 && !stock_ext_mode() &&
                    stock_front_source() == front && !load(&state.lost) &&
                    owner() == root && back()) {
                    struct avh_art_job job = {sess, fb->item, 0, 0, 0};
                    avh_art_read(&job);
                    issue(ART, now, 0, &job, 0, 0);
                }
                avh_art_request.code = 0;
            }
        }
    }
}

static int grant_live(uint32_t root) {
    return root && ready() && !load(&state.lost) && !load(&state.bypass) &&
           load(&state.focus) && load(&state.visible) && load(&state.root) == root && back();
}

static int sync_volume(uint32_t now, uint32_t osd) {
    uint32_t last = state.vol_last_packed;
    if (!state.volume_key && !osd && !state.osd_active && last &&
        now - state.volume_ms < VOLUME_POLL_MS)
        return 1;
    state.volume_key = 0;
    state.volume_ms = now;
    uint32_t vol = stock_master_vol(), mute = stock_main_mute();
    if (vol > 40) vol = 0xff;
    if (mute > AVH_MUTE_ATT) mute = AVH_MUTE_UNKNOWN;
    /* Stock can change level without creating window 31/24 (0x42ce90).
     * Mirror confirmed changes even then. Keep this timeout independent
     * of ownership and touch cancellation, which require a real OSD. */
    uint32_t old_vol = last & 0xffu, old_mute = (last >> 8) & 0xffu;
    int hud = osd != 0;
    if (!osd && !state.osd_active && last) {
        if ((vol <= 40 && old_vol <= 40 && vol != old_vol) ||
            (mute && old_mute && mute != old_mute)) {
            state.volume_hud_ms = now;
            hud = 1;
        } else if ((last & (1u << 16)) && now - state.volume_hud_ms < VOLUME_HUD_MS) {
            hud = 1;
        }
    }
    /* The high bit distinguishes an unsampled grant from volume zero. */
    uint32_t packed = 0x80000000u | vol | (mute << 8) | ((uint32_t)hud << 16);
    if (osd != state.osd_active)
        log_event(now, AVH_LOG_VOLUME_OSD, vol, mute, osd);
    state.osd_active = osd;
    if (packed != state.vol_last_packed) {
        if (issue(VOLUME, now, packed, 0, 0, 0) < 0) return 0;
        state.vol_last_packed = packed;
    }
    return 1;
}

__attribute__((noinline))
static uint32_t read_bt_devices(struct avh_telemetry *t) {
    _Alignas(4) uint8_t list[0x284];
    avh_zero_bytes(list, sizeof list);
    stock_bt_paired_list(list);
    uint32_t connected = stock_bt_connected(), slot = stock_bt_active_slot();
    uint32_t hfp_state = stock_bt_hfp_state(), hfp = stock_bt_hfp_slot();
    if (t) {
        t->bt_connected = connected == 1;
        t->bt_active_slot = slot <= 5 ? slot : 0;
        t->bt_hfp_state = hfp_state;
        t->bt_hfp_slot = hfp <= 5 ? hfp : 0;
    }
    uint32_t occupied = 0;
    uint64_t fingerprint = UINT64_C(14695981039346656037);
    int valid = connected <= 1 && hfp_state <= 1 && stock_bt_ready() == 1;
    /* 0x2036e5e0 copies a four-byte header and five 128-byte records.
     * 0x20534b10 enumerates names, while 0x2036e824 compares the 12
     * address digits. Include the whole occupied record in the local
     * FNV-1a fingerprint, even bytes beyond the displayed name. */
    for (unsigned i = 0; i < 5; ++i) {
        const uint8_t *entry = list + 0x80 * i;
        const uint8_t *name = entry + 0x2d;
        if (!*name) {
            if (entry[0x0d]) valid = 0;
            continue;
        }
        occupied |= 1u << i;
        for (unsigned j = 0; j < 12; ++j) {
            uint8_t c = entry[0x0d + j];
            if (!((c >= '0' && c <= '9') || (c >= 'A' && c <= 'F') ||
                  (c >= 'a' && c <= 'f'))) valid = 0;
        }
        for (unsigned j = 4; j < 4 + 0x80; ++j)
            fingerprint = (fingerprint ^ entry[j]) * UINT64_C(1099511628211);
        if (!t) continue;
        t->bt_slot_caps[i] = entry[0x06];
        ++t->bt_paired_count;
        avh_copy_utf8(t->bt_names[i], sizeof t->bt_names[i], name, 0x80 - 0x2d);
        if (t->bt_connected && slot == i + 1)
            avh_copy_utf8(t->bt_device, sizeof t->bt_device, name, 0x80 - 0x2d);
    }
    uint32_t audio = connected ? slot : 0, hands_free = hfp_state ? hfp : 0;
    if (!valid || !occupied ||
        (connected && (!audio || audio > 5 || !(occupied & (1u << (audio - 1))))) ||
        (hfp_state && (!hands_free || hands_free > 5 || !(occupied & (1u << (hands_free - 1)))))) {
        state.bt_occupied = 0;
        return 0;
    }
    if (state.bt_occupied != occupied || state.bt_fingerprint != fingerprint ||
        state.bt_audio != audio || state.bt_hands_free != hands_free) {
        /* Dispatch may invalidate a snapshot, but only telemetry can
         * establish a new one. Even a later reversal needs fresh consent. */
        if (!t) {
            state.bt_occupied = 0;
            return 0;
        }
        state.bt_occupied = occupied;
        state.bt_fingerprint = fingerprint;
        state.bt_audio = audio;
        state.bt_hands_free = hands_free;
        if (++state.bt_generation == 0) ++state.bt_generation;
    }
    if (t) t->bt_generation = state.bt_generation;
    return occupied;
}

#include "pairing.h"
#include "dial.h"
#include "pair_prompt.h"

/* Single-phone hook at 0x204775b0. TEL (7) is a valid front here only.
 * 0x2036c600 and 0x2036c4ec target the current call slot implicitly.
 * Reject a second phone, supplementary calls and the extra command 33
 * issued at 0x2036c674. No caller ID or registration data in the token. */
static uint32_t single_call_route(void) {
    uint32_t hfp = stock_bt_hfp_state();
    if (hfp < 2 || hfp > 4) return 0;
    uint32_t front = stock_front_source();
    if (front < AVH_SYS_MIN || front > AVH_SYS_MAX || stock_ext_mode() ||
        stock_carplay_active() || stock_carplay_interrupt() || stock_aap_connected() ||
        stock_aap_call_active() || stock_aap_interrupt() || stock_cam_mode() ||
        avh_source_idl_locked() || avh_source_priority_blocked() ||
        stock_window() != HOME_ID || stock_bt_ready() != 1) return 0;
    const uint8_t *bank = stock_bt_control_bank();
    if (!bank || bank[1270] || stock_bt_other_call() || stock_bt_other_hfp()) return 0;
    uint32_t slot = stock_bt_call_slot();
    if (!slot || slot > 5 || stock_bt_hfp_slot() != slot || stock_bt_hfp_state() != hfp)
        return 0;
    return (front << 16) | (slot << 8) | hfp;
}

static void next_call_serial(void) {
    if (++state.call_serial == 0) ++state.call_serial;
}

/* Sample before processing even a held contact. Cancel the gesture on a
 * route change and force fresh telemetry instead of waiting for the poll. */
static int call_changed(uint32_t now) {
    uint32_t route = single_call_route();
    uint32_t gap = __atomic_exchange_n(&state.call_gap, 0, __ATOMIC_ACQ_REL);
    int changed = dial_page() && state.dial_route && (gap || dial_route() != state.dial_route);
    if (changed) state.dial_route = 0;
    if (route == state.call_route && !(gap && route) && !changed) return 0;
    state.call_route = route;
    next_call_serial();
    state.telemetry_ms = now - TELEMETRY_POLL_MS;
    return 1;
}

static void read_phone(struct avh_telemetry *t) {
    read_dial(t);
    uint32_t route = ((uint32_t)t->front_source << 16) |
                     ((uint32_t)t->bt_hfp_slot << 8) | t->bt_hfp_state;
    if (route && route == state.call_route && route == single_call_route())
        t->bt_call_token = state.call_serial;
}

static void perform_call(const struct native_action *action, uint32_t root, uint32_t focus) {
    uint32_t route = state.call_route;
    if (!route || load(&state.call_gap) || !action->b || (uint32_t)action->b != state.call_serial) return;
    /* Consume even on a late rejection, so a new report can re-arm the UI.
     * Stock return 1 means submitted only. Never retry without a fresh tap. */
    next_call_serial();
    if ((uint32_t)action->a != (route & 255u) ||
        (action->op == AVH_ACT_BT_ANSWER && action->a != 2) ||
        single_call_route() != route || !grant_live(root) ||
        load(&state.focus) != focus || owner() != root) return;
    if (action->op == AVH_ACT_BT_ANSWER) (void)stock_bt_answer();
    else if (action->op == AVH_ACT_BT_HANGUP) (void)stock_bt_hangup();
}

static void read_bt_mac(uint8_t mac[18]) {
    const uint8_t *bank = stock_bt_info_bank();
    if (!bank) return;
    unsigned n = 0;
    for (unsigned i = 0; i < 12; ++i) {
        uint8_t c = bank[0x1c5ad + i];
        if (c >= 'a' && c <= 'f') c -= 'a' - 'A';
        if (!((c >= '0' && c <= '9') || (c >= 'A' && c <= 'F'))) {
            avh_zero_bytes(mac, 18);
            return;
        }
        if (i && !(i & 1)) mac[n++] = ':';
        mac[n++] = c;
    }
    mac[n] = 0;
}

static void read_projection(struct avh_telemetry *t) {
    t->smartphone_mode = stock_smartphone_mode();
    t->usb_mtp_mode = stock_usb_mtp_mode();
    const uint8_t *label = 0;
    if (t->carplay_raw == 1) {
        if (stock_carplay_audio_req() == 1) t->proj_audio_focus |= AVH_PROJ_CP_AUDIO;
        label = stock_carplay_dev_id();
    } else if (t->aap_connected == 1) {
        if (stock_aap_media_focus() == 1) t->proj_audio_focus |= AVH_PROJ_AA_MEDIA;
        if (stock_aap_nav_audio() == 1) t->proj_audio_focus |= AVH_PROJ_AA_NAV;
        /* 0x2045e548 routes 1 to Home and 2 to stock_aap_show. */
        if (stock_aap_video_focus() == 2) t->proj_audio_focus |= AVH_PROJ_AA_VIDEO;
        if (stock_aap_call_active() == 1) t->proj_audio_focus |= AVH_PROJ_AA_CALL;
        label = stock_aap_media_title();
    }
    if (label) avh_copy_utf8(t->proj_phone_name, sizeof t->proj_phone_name, label, 64);
}

/* Source 16 also carries Android Auto music. Pioneer's selector at
 * 0x205da018 chooses group 24 before examining the USB media type.
 * Keep the signed level bound to that group, including the idle CarPlay
 * state. No authority here to open projection, change prompts or select USB. */
static uint32_t android_level_ticket(void) {
    uint32_t root = load(&state.root);
    if (stock_front_source() != AVH_SYS_USB || stock_aap_connected() != 1 ||
        stock_aap_media_focus() != 1 || stock_aap_nav_audio() ||
        stock_aap_call_active() || stock_parking_brake() != 2 ||
        !grant_live(root) || owner() != root ||
        guidance_route() != ((AVH_SYS_USB << 24) | (AVH_EXT_AAP << 16))) return 0;
    const uint8_t *bt = stock_bt_control_bank();
    uint32_t cp = stock_carplay_active();
    int32_t db = stock_sla_level();
    if (!bt || bt[0x480] == 3 || word(0xa0475398) || (cp && cp != 3) ||
        db < -4 || db > 4 || stock_front_source() != AVH_SYS_USB ||
        stock_aap_connected() != 1 || stock_ext_mode()) return 0;
    return AVH_SYS_USB | (24u << 8) | (cp << 16) | ((uint32_t)(uint8_t)db << 24);
}

/* Ordinary telemetry pauses while a button is held. A lost route stays
 * invalid until the next press, including when playback resumes on USB. */
static uint32_t usb_level_ticket(void) {
    if (state.page != MATERIAL_PAGE_SETTINGS || state.detail != 4 ||
        stock_front_source() != AVH_SYS_USB || stock_ext_mode()) return 0;
    if (stock_aap_connected()) return android_level_ticket();
    uint32_t type = stock_usb_media_type();
    int32_t db = stock_sla_level();
    if (type < 1 || type > 2 || db < -4 || db > 4 || stock_aap_connected()) return 0;
    return AVH_SYS_USB | (type << 8) | ((uint32_t)(uint8_t)db << 24);
}

static void check_usb_level_contact(int down) {
    if (down) state.usb_level_contact = usb_level_ticket();
    else if (state.usb_level_contact && state.usb_level_contact != usb_level_ticket())
        state.usb_level_contact = 0;
}

/* The stock SLA group switch at 0x205d9e40 checks Disc form and USB
 * media type (not USB device type). All its getters return the signed byte
 * at display + 0x1c4b2. Report an unavailable value outside the UI range. */
static int32_t read_source_level(uint32_t front, uint32_t ext) {
    if (ext != 0) return INT8_MAX;
    switch (front) {
    case AVH_SYS_RADIO:
        /* The group at 0x205d9f78 maps AM to 1. FM is the reference
         * and shares front source 2, so a front-source check alone is unsafe. */
        if (stock_radio_band_type() != 2 || stock_radio_subband() > 2) return INT8_MAX;
        break;
    case AVH_SYS_BTAUDIO:
    case AVH_SYS_AUX:
    case 13: /* Composite AV, distinct from AUX */
        break;
    case AVH_SYS_USB: {
        uint32_t type = stock_usb_media_type();
        if (stock_aap_connected() || type < 1 || type > 2) return INT8_MAX;
        break;
    }
    case AVH_SYS_DISC: {
        uint32_t form = stock_disc_form();
        if (form < 2 || form > 18) return INT8_MAX;
        break;
    }
    default: return INT8_MAX;
    }
    int32_t db = stock_sla_level();
    return db >= -4 && db <= 4 ? db : INT8_MAX;
}

/* 0x20383790 -> 0x2038c038 dereferences the status bank without a null
 * check. This is the input switch (+0x132), distinct from multi-valued
 * AV input key 88, which can also enable a second camera. */
static uint32_t camera_input(void) {
    uint32_t bank = word(0xa0403750);
    if (bank < 0xa0005000 || bank > 0xa0d923a8 - 0x134 || (bank & 3)) return 0;
    uint32_t input = stock_cam_setting();
    return input == 1 || input == 2 ? input : 0;
}

static uint32_t camera_signal(void) {
    uint32_t format = stock_cam_signal();
    return format >= 1 && format <= 6 && stock_cam_signal_saved() == format ? format : 0;
}

static int linux_link_receive(const uint8_t *p);
#define AVH_LINK_RECEIVE(p) linux_link_receive(p)
#include "phone_volume.h"
#include "bt_art.h"

/* panel/src/home/bt_art.rs */
extern int32_t material_bt_art(uint32_t focus, uint32_t session, uint32_t item,
                               uint32_t generation, uint32_t total, uint32_t index,
                               const uint8_t *data);

static int32_t bt_art_push(const struct bt_art_job *job) {
    return material_bt_art(load(&state.focus), ba.session, ba.item, ba.generation,
                           ba.total, ba.next, job->show ? 0 : job->data);
}

static int32_t bt_art_apply(uint32_t show, const uint8_t *data) {
    struct bt_art_job job = {show, data, MATERIAL_STATE};
    if (issue(BT_ART, stock_tick(), 0, &job, 0, 0) < 0)
        return MATERIAL_STATE;
    return job.rc;
}

/* Runs every drain, not at the source poll rate, so a cover arrives quickly. */
static void sync_bt_art(uint32_t now, uint32_t root) {
    if (load(&state.disabled) || load(&state.lost) || load(&state.bypass) ||
        !load(&state.focus) || !load(&state.visible) || load(&state.pressed) ||
        owner() != root || !back())
        return;
    if (state.source != MATERIAL_BLUETOOTH || !state.session ||
        state.last_fb_source != MATERIAL_BLUETOOTH || state.last_fb_session != state.session ||
        state.last_fb_front != AVH_SYS_BTAUDIO || !state.last_fb_item ||
        stock_front_source() != AVH_SYS_BTAUDIO || stock_ext_mode()) {
        bt_art_stop();
        return;
    }
    bt_art_poll(now, state.session, state.last_fb_item, bt_art_apply);
}
#include "inputs.h"
#include "mix.h"
#include "video.h"
#include "radio_settings.h"
#include "steering.h"
#include "linux_link.h"

static int camera_can_open(uint32_t input, uint32_t mode) {
    /* 0x20408250 is the outstanding one-shot request, not video lock. */
    return input == 2 && (mode == 0 || mode == 2) && !word(0xa0475398) &&
           !phone_busy() && stock_cam_allowed() == 1;
}

__attribute__((noinline))
static void sync_telemetry(uint32_t now, uint32_t root) {
    if (load(&state.pressed))
        return;
    /* The stock SRC key and external source changes need no Material tap.
     * Compare the cheap routing getters each drain. Keep the full snapshot
     * on its usual cadence unless the receiver actually changed routes. */
    uint32_t front = stock_front_source(), ext = stock_ext_mode();
    phone_volume_poll(now, front, ext);
    linux_link_poll(now);
    if (state.telemetry_valid && front == state.telemetry_front && ext == state.telemetry_ext &&
        now - state.telemetry_ms < (ta_wait.field && now - ta_wait.since < TA_TIMEOUT_MS ?
                                     TA_REFRESH_MS : state.guide_wait || state.mix_pending ? GUIDE_REFRESH_MS :
                                     radio_pty_poll(now, front) || load(&state.wheel_capture) ? 175u : TELEMETRY_POLL_MS))
        return;
    /* TEL can supply the call screen but never creates a playback session.
     * Defer other interrupted routes while Home owns the display. */
    if (front != AVH_SYS_TEL_INTERRUPT && avh_source_interrupt_blocked(front))
        return;
    struct avh_telemetry t;
    avh_zero_bytes((uint8_t *)&t, sizeof t);
    const uint8_t *fw = stock_fw_version_buf();
    if (fw) {
        avh_copy_ascii(t.fw_main, sizeof t.fw_main, fw + 0x12, 5);
        avh_copy_ascii(t.fw_bt, sizeof t.fw_bt, fw + 0x59, 11);
    }
    avh_copy_ascii(t.fw_mecha, sizeof t.fw_mecha, stock_mecha_version(), 12);
    t.bt_audio_en = stock_bt_audio_setting();
    t.bt_play_state = stock_bt_play_state();
    read_bt_devices(&t);
    read_bt_mac(t.bt_local_mac);
    read_pairing(&t);
    read_pair_prompt(&t);
    uint32_t autoconn = stock_bt_autoconn(), visibility = stock_bt_visibility();
    t.bt_autoconn = autoconn <= 1 ? autoconn : 0xff;
    t.bt_visibility = visibility <= 1 ? visibility : 0xff;
    t.bt_autoanswer = stock_bt_autoanswer();
    t.front_source = front;
    t.carplay_raw = stock_carplay_active();
    t.aap_connected = stock_aap_connected();
    t.aap_allowed = stock_aap_allowed();
    t.ext_mode = ext;
    t.usb_dev_type = stock_usb_device_type();
    read_projection(&t);
    guidance_telemetry(&t, now);
    t.speaker_mode = stock_speaker_mode();
    t.rear_out = stock_rear_out();
    t.master_vol = (uint8_t)state.vol_last_packed;
    t.mute_state = (uint8_t)(state.vol_last_packed >> 8);
    struct avh_light_cap cap;
    t.thermal_zone = t.thermal_cap = 0xff;
    if (avh_light_sample_cap(&cap)) {
        t.thermal_zone = cap.zone;
        t.thermal_cap = cap.duty;
    }
    t.backlight_duty = (uint8_t)avh_light_readback();
    t.top_window = stock_window();
    t.vol_osd_active = state.osd_active;
    _Alignas(4) uint8_t alt[4];
    if (stock_source_masks(t.avail_mask, alt) != 2)
        avh_zero_bytes(t.avail_mask, sizeof t.avail_mask);
    avh_media_telemetry(&t);
    t.aux_en = stock_aux_setting();
    input_telemetry(&t);
    mix_telemetry(&t);
    video_telemetry(&t);
    radio_settings_telemetry(&t);
    wheel_telemetry(&t);
    t.cam_en = camera_input();
    t.cam_polarity = t.cam_en ? stock_cam_polarity() : 0;
    t.cam_signal = camera_signal();
    t.cam_guides = stock_cam_guides();
    t.cam_mode = stock_cam_mode();
    t.cam_allowed = front != AVH_SYS_TEL_INTERRUPT && camera_can_open(t.cam_en, t.cam_mode);
    /* STSMNG + 0x1c4b1: Off, FL, FR, All, Front. Material orders Front before All. */
    static const uint8_t map[6] = {0xff, 0, 1, 2, 4, 3};
    uint32_t pos = stock_listen_pos();
    t.listen_pos = pos < sizeof map ? map[pos] : 0xff;
    t.ta_mode = stock_ta_mode();
    ta_telemetry(&t, now);
    if (word(0xa01b991cu) >= 822u) {
        t.ta_mask |= 0x40;
        if (music_full_range()) t.ta_mask |= 0x20;
    }
    if (front == AVH_SYS_USB && t.aap_connected) {
        uint32_t ticket = android_level_ticket();
        t.sla_db = ticket && t.carplay_raw == ((ticket >> 16) & 255u) &&
                   t.proj_audio_focus == AVH_PROJ_AA_MEDIA ?
                   (int8_t)(ticket >> 24) : INT8_MAX;
    } else {
        t.sla_db = read_source_level(front, ext);
    }
    t.autoeq_en = stock_autoeq_enabled();
    t.autoeq_mic = stock_autoeq_mic();
    t.autoeq_measured = stock_autoeq_measured();
    t.autoeq_status = stock_autoeq_status();
    t.parking_brake = stock_parking_brake();
#ifdef AVH_VM_DISPLAY
    t.wifi_state = VM_MEDIA->wireless[0];
    t.wifi_configured = VM_MEDIA->wireless[1];
    t.wifi_platform = VM_MEDIA->wireless[2];
    t.wifi_error = VM_MEDIA->wireless[3];
#else
    /* The ISC startup word identifies stock Linux. A higher version alone
     * proves neither the adapter overlay nor a running wireless service. */
    if (word(0xa01b991cu) == 820u)
        t.wifi_state = AVH_WIFI_USB_ONLY;
    else
        linux_link_telemetry(&t);
#endif
    /* Above 820 the report comes from the overlay's reply, never from the
     * version word. No reply means unknown, even with a wired session. */
    uint32_t brk = word(0xa06481c8);
    if (brk >= RESERVED_END && brk <= LIMIT)
        t.stock_heap_free = LIMIT + 1u - brk;
    t.mat_heap_peak = state.peak;
    t.spk_levels[0] = stock_spk_level_fl();
    t.spk_levels[1] = stock_spk_level_fr();
    t.spk_levels[2] = stock_spk_level_rl();
    t.spk_levels[3] = stock_spk_level_rr();
    avh_picture_values(t.pic_vals);
    read_phone(&t);
    /* Never bind settings or a playback session to a mixed source report. */
    if (!grant_live(root) || owner_continuity(0) != root ||
        stock_front_source() != front || stock_ext_mode() != ext ||
        (front != AVH_SYS_TEL_INTERRUPT && avh_source_interrupt_blocked(front))) return;
    if (t.bt_generation && t.bt_generation == pv.generation) t.phone_volume = pv.ticket;
    uint8_t bt = t.bt_active_slot | (t.bt_connected << 3) | (t.bt_play_state << 4);
    if (state.last_bt != bt)
        log_event(now, AVH_LOG_BT_EVENT, t.bt_active_slot, t.bt_connected, t.bt_play_state);
    state.last_bt = bt;
    linux_link_snapshot(&t);
    /* The requested source can become active between drains. The telemetry
     * repaint must not delay its first playback report behind a pending flip. */
    if (state.session && state.telemetry_valid &&
        (front != state.telemetry_front ||
         (front == AVH_SYS_BTAUDIO && t.bt_generation != state.last_fb_bt_generation)))
        state.want_query = 1;
    state.telemetry_ms = now;
    state.telemetry_valid = 1;
    state.telemetry_front = t.front_source;
    state.telemetry_ext = t.ext_mode;
    issue(TELEMETRY, now, 0, &t, 0, 0);
}

/* Task-31 service bridge. Runs only outside avh_call() while Material Home
 * holds a live, visible, validated Home grant. Never overrides factory
 * illumination or sound before explicit user edits, and never fights a later
 * stock override once a one-shot light request has been applied. */
static void sync_services(uint32_t now) {
    uint32_t root = load(&state.root);
    uint32_t osd;
    if (!grant_live(root) || owner_continuity(&osd) != root || !sync_volume(now, osd))
        return;
    if (state.log_count && issue(FLUSH_LOG, now, 0, 0, 0, 0) < 0)
        return;
    sync_telemetry(now, root);
    if (osd || !grant_live(root) || owner() != root)
        return;
    catalog_poll(now);
    /* Consume the most recent LIGHT from this batch, including MOVE while
     * pressed and the final UP. A pending repaint must not stall a drag. */
    if (state.light_armed && state.light_dirty && state.light_retries == 0)
        apply_light_once(now);
    if (state.last_drain_ms) {
        uint32_t dt = now - state.last_drain_ms;
        if (dt >= 10u && dt <= 35u) {
            if (state.realtime_frames < 8u)
                ++state.realtime_frames;
        } else if (dt > 80u) {
            state.realtime_frames = 0u;
        }
    }
    state.last_drain_ms = now;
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
                    apply_light_once(now);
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
    if (!state.want_select && !state.want_transport)
        sync_source_feedback(now, root);
    sync_bt_art(now, root);
    if (!load(&state.disabled) && !load(&state.lost) && !load(&state.bypass) &&
        load(&state.focus) && load(&state.visible) && owner() == root && back()) {
        if (load(&state.pressed)) {
            check_radio_permission();
            check_guidance_permission();
            check_input_permission(0);
            check_usb_level_contact(0);
            check_fit_contact(0);
            check_wheel_contact(0);
            check_sound_permission();
        }
        if (avh_sound_pending())
            avh_sound_sync(now);
        if (!load(&state.pressed) && !state.ignoring && !avh_sound_pending())
            sync_sound_seed(now, root, 0);
        if (!load(&state.pressed) && !state.pending) {
            if (!state.anim_armed && state.realtime_frames >= 6u) {
                state.anim_armed = 1u;
                state.anim_ms = now;
                (void)issue(ANIM, now, 0, 0, 0, 0);
            }
#ifndef AVH_VM_DISPLAY
            else if (state.anim_active && now - state.anim_ms >= ANIM_POLL_MS) {
                state.anim_ms = now;
                (void)issue(ANIM, now, 0, 0, 0, 0);
            }
#endif
        }
    }
}

static uint32_t perform_bt_action(uint32_t op, uint32_t arg, uint32_t generation) {
    if (stock_bt_ready() != 1 || stock_bt_hfp_state() >= 2) return 0;
    const uint8_t *bank = stock_bt_control_bank();
    if (!bank || bank[0x480] == 3) return 0; /* Pairing started after the last poll. */
    uint32_t busy1 = stock_bt_busy1(), busy2 = stock_bt_busy2();
    if (busy1 == 1 || busy1 == 2 || busy2 == 1 || busy2 == 3) return 0;
    switch (op) {
    case AVH_ACT_BT_SELECT_DEV:
    case AVH_ACT_BT_CONNECT:
    case AVH_ACT_BT_DISCONNECT:
    case AVH_ACT_BT_DELETE:
    case AVH_ACT_BT_CLEAR_MEM: {
        uint32_t hfp_only = (op == AVH_ACT_BT_CONNECT) && ((generation & 0x80000000u) != 0u);
        uint32_t gen = hfp_only ? (generation & 0x7fffffffu) : generation;
        if (!gen || gen != state.bt_generation || !state.bt_occupied ||
            stock_bt_connect_busy() != 0 || !read_bt_devices(0)) return 0;
        if (op == AVH_ACT_BT_CLEAR_MEM)
            return arg == 0 ? stock_bt_clear_mem() : 0;
        if (arg < 1 || arg > 5 || !(state.bt_occupied & (1u << (arg - 1)))) return 0;
        int audio_active = state.bt_audio == arg;
        int hfp_active = state.bt_hands_free == arg;
        int active = audio_active || hfp_active;
        if (op == AVH_ACT_BT_CONNECT) {
            if (hfp_only)
                return (audio_active && !hfp_active) ? stock_bt_connect(arg, 0) : 0;
            if (active) return 0;
            uint32_t rc = stock_bt_connect(arg, 0);
            stock_bt_select_device(arg, 1);
            return rc ? rc : 1u;
        }
        if (op == AVH_ACT_BT_DISCONNECT)
            return active ? stock_bt_disconnect(arg, 255) : 0;
        if (op == AVH_ACT_BT_DELETE)
            return stock_bt_del_ready() == 1 ? stock_bt_delete(arg) : 0;
        stock_bt_select_device(arg, 1);
        return 1;
    }
    case AVH_ACT_BT_AUTOCONN: {
        if (arg > 1) return 0;
        /* This is a toggle. Never invert an unknown or already correct value. */
        uint32_t current = stock_bt_autoconn();
        return current <= 1 && current != arg ? stock_bt_cmd(2, 0) : 0;
    }
    case AVH_ACT_BT_VISIBILITY:
        return arg <= 1 ? stock_bt_cmd(arg ? 24 : 25, 0) : 0;
    case AVH_ACT_BT_AUTOANSWER:
        return arg <= 1 ? stock_bt_cmd(arg ? 18 : 19, 0) : 0;
    default: return 0;
    }
}

static int camera_granted(void) {
    uint32_t root = load(&state.root);
    return !phone_busy() && !avh_source_interrupt_blocked(stock_front_source()) &&
           grant_live(root) && owner() == root;
}

static uint32_t camera_action(uint32_t op, uint32_t arg, int32_t b) {
    if (op != AVH_ACT_CAM_SIGNAL && (arg > 1 || b != 0)) return 0;
    uint32_t input = camera_input(), mode = stock_cam_mode();
    if (op == AVH_ACT_OPEN_CAMERA) {
        if (arg || !camera_can_open(input, mode) || !camera_granted()) return 0;
        /* Stock AV source button 0x20431924, 0x2043199c..a0. The one-shot
         * flag lets the stock event handler open 18 without closing Home
         * (0x204055ac..610). Never synthesize a reverse event or window. */
        stock_cam_prepare();
        if (camera_input() != 2 || stock_cam_mode() != mode || !camera_granted()) return 0;
        stock_cam_manual();
        stock_cam_start();
        return AVH_SOURCE_DISPATCHED;
    }
    if (!input || mode || word(0xa0475398) || stock_parking_brake() != 2) return 0;
    if (op == AVH_ACT_CAM_EN) {
        /* 0x203837dc and 0x203b3114: boolean input commands, not NVRAM keys. */
        if (input != 2 - arg || !camera_granted()) return 0;
        return stock_cam_cmd(arg ? 44 : 45, 0);
    }
    if (input != 2) return 0;
    if (op == AVH_ACT_CAM_POLARITY) {
        /* 0x204db7b0 selects command 46/47 from 0x20cc4900. */
        if (stock_cam_polarity() != 2 - arg || !camera_granted()) return 0;
        return stock_cam_cmd(46 + arg, 0);
    }
    if (op == AVH_ACT_CAM_SIGNAL) {
        /* Camera row 0x20db8810 -> 0x20508d3c. Require the cached format
         * and its saved value to agree with the snapshot the user edited. */
        if (!arg || arg > 6 || b < 1 || b > 6 || arg == (uint32_t)b ||
            camera_signal() != (uint32_t)b || !camera_granted()) return 0;
        stock_cam_signal_set(arg);
        return camera_signal() == arg;
    }
    /* 0x20507074 selects 1/2 from 0x20cc4940. Only change stock guide
     * visibility. No coordinates from the Material illustration are used. */
    if (op != AVH_ACT_CAM_GUIDES || stock_cam_guides() != 2 - arg ||
        !camera_granted()) return 0;
    stock_cam_guides_set(1 + arg);
    return stock_cam_guides() == 1 + arg;
}

static uint16_t dap_crc16(const uint8_t *data, unsigned len) {
    uint16_t crc = 0xffffu;
    for (unsigned i = 0; i < len; ++i) {
        crc ^= (uint16_t)data[i] << 8;
        for (unsigned bit = 0; bit < 8; ++bit)
            crc = (uint16_t)((crc << 1) ^ ((crc & 0x8000u) ? 0x1021u : 0u));
    }
    return crc;
}

/* Event 0x287 carries raw 0..6 (file 0x2bb074). The getter uses the
 * decoded byte from 0x2d2c2c, table 0x5d3c34: raw + 1. Stock also blocks
 * input for decoded 2..4 at 0x316b00. Reject unknown reports as well. */
static int autoeq_idle(void) {
    uint32_t status = stock_autoeq_status();
    return status == 1 || (status >= 5 && status <= 7);
}

static void gate_music(uint32_t *bits, uint32_t *pair) {
    if (stock_speaker_mode() != AVH_MODE_STANDARD ||
        !autoeq_idle() || stock_autoeq_enabled() != 1u) {
        *bits &= 0x7fffu;
        *pair &= 255u;
        return;
    }
    if ((*bits >> 15) && !music_full_range()) *bits &= 0x7fffu;
    if ((*pair >> 8) && stock_ta_mode() != 1u) *pair &= 255u;
}

/* Execute only explicit native requests. All arguments originate in the
 * shared ABI and are checked before narrowing to the stock command widths. */
static int parked_action_eligible(uint32_t front) {
    uint32_t cp = stock_carplay_active(), root = load(&state.root);
    return (cp == 0 || cp == 3) && !stock_aap_connected() &&
           !stock_ext_mode() && !stock_cam_mode() && !phone_busy() &&
           !avh_source_interrupt_blocked(front) && stock_parking_brake() == 2 &&
           grant_live(root) && owner() == root && !avh_vol_osd_flags() &&
           stock_front_source() == front;
}

/* The 8.11 date editor at 0x206066d4 forwards calendar fields to the stock
 * six-byte BCD service. Its + and - handlers at 0x20606a84 and 0x20606b20
 * pass 1 and 2. The service returns 1 on dispatch, before RTC feedback. */
extern uint32_t stock_datetime_set(uint32_t year, uint32_t month, uint32_t day,
                                   uint32_t hour, uint32_t minute, uint32_t direction);
static uint32_t apply_receiver_clock(uint32_t target, uint32_t expected) {
    const uint32_t jan_2000 = 10957u * 1440u;
    uint32_t front = stock_front_source();
    if (target < jan_2000 || target > AVH_CLOCK_MINUTES_MAX || !expected ||
        target == expected || expected != state.local || front < 1 || front > 34 ||
        !state.clock_sampled || !state.clock.has_sample || state.clock.stale ||
        !input_contact_valid(front) || !autoeq_idle() || !parked_action_eligible(front)) return 0;
    uint32_t days = (target - jan_2000) / 1440u, year = 2000, month = 1, n;
    while (days >= (n = 337u + avh_clock_days_in_month(year, 2))) {
        days -= n;
        ++year;
    }
    while (month < 12 && days >= (n = avh_clock_days_in_month(year, month))) {
        days -= n;
        ++month;
    }
    if (avh_clock_read(&state.clock, stock_tick()) != expected ||
        !input_contact_valid(front) || !autoeq_idle() || !parked_action_eligible(front)) return 0;
    return stock_datetime_set(year, month, days + 1, target / 60u % 24u,
                              target % 60u, target > expected ? 1 : 2);
}

#include "catalog.h"

static uint32_t perform_action(uint32_t op, int32_t a, int32_t b, int *log_sys_action) {
    uint32_t arg = (uint32_t)a;
    switch (op) {
    case AVH_ACT_VOL_UP: return stock_audio_cmd(0, 0);
    case AVH_ACT_VOL_DOWN: return stock_audio_cmd(1, 0);
    case AVH_ACT_MUTE_TOGGLE:
        if (arg < AVH_MUTE_CLEAR || arg > AVH_MUTE_ATT || stock_main_mute() != arg)
            return 0;
        return stock_audio_cmd(5, 0);
    case AVH_ACT_ATT_TOGGLE: return stock_audio_cmd(4, 0);
    case AVH_ACT_SPK_LEVEL: return avh_speaker_step(arg, b);
    case AVH_ACT_LISTEN_POS: {
        if (arg > 4) return 0;
        uint32_t mode = stock_speaker_mode(), allowed = 0;
        if (mode != AVH_MODE_STANDARD && (mode != AVH_MODE_NETWORK || arg == 4)) return 0;
        (void)stock_audio_can_stage(&allowed);
        return allowed == 1 ? stock_audio_cmd(49 + arg, 0) : 0;
    }
    case AVH_ACT_SLA: {
        /* The wire value at 0x20ce2290 is signed +4..-4, used at 0x205da97c.
         * The payload carries no source, so revalidate the sender's route. */
        uint32_t stamp = (uint32_t)b, front = stamp & 255u;
        if (a < -4 || a > 4 || front != stock_front_source()) return 0;
        if (front == AVH_SYS_USB && stamp != front) {
            if (state.page != MATERIAL_PAGE_SETTINGS || state.detail != 4 ||
                stamp != state.usb_level_contact || stamp != android_level_ticket() ||
                (int8_t)(stamp >> 24) == a) return 0;
            state.usb_level_contact = 0;
            uint8_t db = (uint8_t)a;
            return stock_audio_value(AVH_VAL_SLA, 1, &db, 0);
        }
        int32_t current = read_source_level(front, stock_ext_mode());
        if (current == INT8_MAX || current == a) return 0;
        if (front == AVH_SYS_USB && state.page == MATERIAL_PAGE_SETTINGS && state.detail == 4) {
            uint32_t ticket = state.usb_level_contact;
            state.usb_level_contact = 0;
            if (!ticket || ticket != usb_level_ticket() || ((ticket >> 8) & 255u) > 2 ||
                (int8_t)(ticket >> 24) != current) return 0;
        }
        if (front == AVH_SYS_RADIO) {
            uint32_t sub = (stamp >> 16) & 255u;
            uint32_t route = front | (2u << 8) | (sub << 16);
            if (stamp != (route | ((uint32_t)(uint8_t)current << 24)) ||
                (state.radio_settings_contact && state.radio_settings_contact != route) ||
                !input_granted(front) || !radio_settings_live(front, 2, sub) ||
                radio_settings_route() != route || stock_sla_level() != current) return 0;
        } else if (stamp != front) return 0;
        if (stock_front_source() != front || stock_ext_mode()) return 0;
        uint8_t db = (uint8_t)a;
        return stock_audio_value(AVH_VAL_SLA, 1, &db, 0);
    }
    case AVH_ACT_TA_SET:
    case AVH_ACT_TA_STEP:
        return ta_action(op, arg, (uint32_t)b, stock_tick());
    case AVH_ACT_CROSSOVER_HP: return avh_high_pass(arg, (uint32_t)b);
    case AVH_ACT_REAR_OUT:
        if (arg > 1 || stock_ext_mode() != 0 || stock_front_source() != 1 ||
            stock_speaker_mode() != AVH_MODE_STANDARD) return 0;
        return stock_audio_cmd(arg ? 68 : 67, 0);
    case AVH_ACT_AUTOEQ:
        if (arg > 1 || b || !autoeq_idle() || (arg && stock_autoeq_measured() != 2)) return 0;
        return stock_audio_cmd(arg ? 11 : 12, 0);
    case AVH_ACT_AUTOEQ_MEASURE:
        /* Only open setup. Window 45 owns mic monitoring (0x4174c8),
         * seat, Start and Stop (0x4c5a18), and brake loss (0x416f44). */
        if (arg || b || !autoeq_idle() || stock_ext_mode() != 0 ||
            stock_parking_brake() != 2 || stock_front_source() != 1 ||
            stock_autoeq_mic() != 2) return 0;
        stock_win_open(45, AVH_WIN_EMPTY, 0, 0);
        break;
    case AVH_ACT_SAVE_SOUND: return stock_audio_cmd(54, 0);
    case AVH_ACT_LOAD_SOUND:
        if (arg == 1 && (b || !autoeq_idle() || stock_autoeq_measured() != 2)) return 0;
        return arg <= 2 ? stock_audio_cmd(55 + arg, 0) : 0;
    case AVH_ACT_DIMMER_PERSIST: return avh_dimmer_persist(arg, b);
    case AVH_ACT_AV_INPUT:
    case AVH_ACT_BEEP:
    case AVH_ACT_BT_RING:
    case AVH_ACT_AV_SIGNAL:
    case AVH_ACT_AUX_SIGNAL:
    case AVH_ACT_APP_RADIO:
    case AVH_ACT_AUTO_MIX:
    case AVH_ACT_DEMO:
    case AVH_ACT_DRIVER_SIDE:
    case AVH_ACT_AA_LAUNCH:
    case AVH_ACT_MUTE_LEVEL:
    case AVH_ACT_KEYBOARD_LANG:
        return autoeq_idle() ? input_action(op, arg, (uint32_t)b) : 0;
    case AVH_ACT_DVD_ASPECT:
    case AVH_ACT_DVD_ANGLE:
    case AVH_ACT_DVD_AUTO:
    case AVH_ACT_PHOTO_INTERVAL:
    case AVH_ACT_DVD_SUBTITLE:
    case AVH_ACT_DVD_AUDIO:
    case AVH_ACT_DVD_MENU:
        return video_action(op, arg, (uint32_t)b);
    case AVH_ACT_SCREEN_FIT:
        return fit_action(arg, (uint32_t)b);
    case AVH_ACT_MIX_DURATION:
    case AVH_ACT_MIX_DISPLAY:
    case AVH_ACT_MIX_CUT:
    case AVH_ACT_MIX_STYLE:
    case AVH_ACT_MIX_FLASH:
    case AVH_ACT_MIX_EFFECT:
    case AVH_ACT_KEY_MEMO:
    case AVH_ACT_KEY_MODE:
    case AVH_ACT_KEY_TONE:
    case AVH_ACT_KEY_LEVEL:
        return autoeq_idle() ? mix_action(op, arg, (uint32_t)b) : 0;
    case AVH_ACT_RADIO_FM_STEP:
    case AVH_ACT_RADIO_AM_STEP:
    case AVH_ACT_RADIO_LOCAL_FM:
    case AVH_ACT_RADIO_LOCAL_AM:
    case AVH_ACT_RADIO_REGIONAL:
    case AVH_ACT_RADIO_ALTERNATE:
    case AVH_ACT_RADIO_AUTO_PI:
    case AVH_ACT_RADIO_ALARM:
    case AVH_ACT_RADIO_TRAFFIC:
    case AVH_ACT_RADIO_NEWS:
        return autoeq_idle() ? radio_settings_action(op, arg, (uint32_t)b) : 0;
    case AVH_ACT_RADIO_PTY:
        return autoeq_idle() ? radio_pty_action(arg, (uint32_t)b) : 0;
    case AVH_ACT_WHEEL_SETUP:
        return wheel_setup_action(arg, (uint32_t)b);
    case AVH_ACT_WHEEL_ASSIGN:
        return wheel_action(arg, (uint32_t)b);
    case AVH_ACT_SMARTPHONE_MODE:
        if (arg < 2 || arg > 4) return 0;
        stock_smartphone_mode_set(arg);
        break;
    case AVH_ACT_USB_MTP:
        if (arg < 1 || arg > 2) return 0;
        stock_usb_mtp_set(arg);
        break;
    case AVH_ACT_BT_SELECT_DEV:
    case AVH_ACT_BT_CONNECT:
    case AVH_ACT_BT_DISCONNECT:
    case AVH_ACT_BT_DELETE:
    case AVH_ACT_BT_CLEAR_MEM:
    case AVH_ACT_BT_AUTOCONN:
    case AVH_ACT_BT_VISIBILITY:
    case AVH_ACT_BT_AUTOANSWER:
        return perform_bt_action(op, arg, (uint32_t)b);
    case AVH_ACT_FOLDER_STEP: return avh_folder_step(a, (uint32_t)b);
    case AVH_ACT_DISC_OPEN: return avh_disc_open();
    case AVH_ACT_AV_OPEN:
        if (b || (arg != 0 && arg != 1)) return 0;
        return avh_av_open(arg == 1);
    case AVH_ACT_MEDIA_LIST:
    case AVH_ACT_LIST_SCROLL:
    case AVH_ACT_LIST_PLAY:
    case AVH_ACT_LIST_BACK:
    case AVH_ACT_LIST_UP:
        return catalog_action(op, a, (uint32_t)b);
    case AVH_ACT_PHONE_VOLUME: return phone_volume_step(a, (uint32_t)b);
    case AVH_ACT_GUIDANCE_STEP:
    case AVH_ACT_GUIDANCE_MUTE: return guidance_action(op, a, (uint32_t)b);
    case AVH_ACT_DAP_SYNC: {
        /* Normal Linux version from ISC startup (0x202ea040). Stock 820
         * must never receive the private SYSTEM opcode. */
        uint32_t linux_build = word(0xa01b991cu);
        if (linux_build < 821u) return 0;
        uint8_t enabled = arg & 1u;
        uint8_t profile = (arg >> 1) & 7u;
        uint8_t ieq = (arg >> 4) & 7u;
        uint8_t dialogue = (arg >> 7) & 3u;
        uint8_t bass = (arg >> 9) & 1u;
        uint8_t leveler = (arg >> 10) & 1u;
        uint8_t virtualizer = (arg >> 11) & 3u;
        uint8_t space = (arg >> 13) & 3u;
        uint32_t width = (uint32_t)b & 255u;
        uint32_t hp = (arg >> 15) & 15u, filter = (arg >> 19) & 3u;
        uint32_t left = ((uint32_t)b >> 8) & 255u, right = ((uint32_t)b >> 16) & 255u;
        if ((arg >> 21) || ((uint32_t)b >> 24) || hp > 9 || (!hp && filter) ||
            left > 80 || right > 80) return 0;
        if ((hp || left || right) && linux_build < 822u) return 0;
        if (profile > 5 || ieq > 5 || dialogue > 3 || virtualizer > 2 ||
            space > 2 || width < 50 || width > 150) return 0;

        /* linux-dap/avh_isc_bridge.c: width precedes space, CRC is LE. */
        uint8_t payload[16] = {
            'D', 'A', 'P', '1', enabled, profile, ieq, dialogue, bass, leveler,
            virtualizer, (uint8_t)width, space, state.dap_seq++
        };
        /* Recheck at the point of send. A legacy frame resets both extensions
         * on a new bridge, including when a hardware gate closes mid-edit. */
        uint32_t bits = arg, pair = (uint32_t)b;
        if (hp || left || right) {
            gate_music(&bits, &pair);
            if ((bits >> 15) || (pair >> 8)) {
                payload[3] = '2';
                payload[4] = (uint8_t)bits;
                payload[5] = (uint8_t)(bits >> 8);
                payload[6] = (uint8_t)(bits >> 16);
                payload[7] = (uint8_t)width;
                payload[8] = (uint8_t)(pair >> 8);
                payload[9] = (uint8_t)(pair >> 16);
                payload[10] = 0;
                payload[11] = 'X';
                payload[12] = '2';
            }
        }
        uint16_t crc = dap_crc16(payload, 14);
        payload[14] = (uint8_t)crc;
        payload[15] = (uint8_t)(crc >> 8);
        *log_sys_action = 1;
        uint32_t rc = stock_isc_send(0, 0xd4, 16, payload, 0);
        if (rc == 0) {
            state.music_bits = bits;
            state.music_pair = pair;
        }
        return rc;
    }
    case AVH_ACT_PIC_ADJUST: return avh_picture_once(arg, b);
    case AVH_ACT_BT_AUDIO_EN:
        if (arg > 1) return 0;
        stock_bt_audio_set(1 + arg);
        return stock_bt_audio_server(arg);
    case AVH_ACT_BT_OPEN_MENU:
        if (arg == 3) stock_phone_open(1, 0);
        else if (arg == 1 || arg == 2) stock_bt_open_menu(arg);
        else return 0;
        break;
    case AVH_ACT_AUX_EN:
        if (arg > 1) return 0;
        stock_aux_set(1 + arg);
        break;
    case AVH_ACT_CAM_EN:
    case AVH_ACT_CAM_GUIDES:
    case AVH_ACT_CAM_POLARITY:
    case AVH_ACT_CAM_SIGNAL:
    case AVH_ACT_OPEN_CAMERA:
        return camera_action(op, arg, b);
    case AVH_ACT_DISPLAY_OFF:
        stock_win_open(28, AVH_WIN_EMPTY, 0, 0);
        break;
    case AVH_ACT_OPEN_PIONEER_SRC: {
        /* A held player exit must not select the old source again if
         * steering controls changed input before the finger was lifted. */
        uint32_t front = arg == MATERIAL_BLUETOOTH ? AVH_SYS_BTAUDIO :
                         arg == MATERIAL_RADIO ? AVH_SYS_RADIO :
                         arg == MATERIAL_USB ? AVH_SYS_USB : 0;
        if (!front || !avh_media_route_live(front)) return 0;
        return avh_source_open_pioneer(arg);
    }
    case AVH_ACT_SET_CLOCK: return apply_receiver_clock(arg, (uint32_t)b);
    case AVH_ACT_SYSTEM_INFO: {
        if (arg || b || !parked_action_eligible(1)) return 0;
        /* Window 44 reads its page separately at 0x20514880. Reset to
         * System as in 0x2050ae14, then push System Information as in
         * 0x205060cc (row 0x79b). Its renderer rechecks brake and source
         * at 0x204dbc60. Only Pioneer may select Firmware Update (0x7f3). */
        stock_settings_depth_set(0);
        stock_settings_page_set(2);
        stock_settings_push(5);
        stock_win_open(44, AVH_WIN_EMPTY, 0, 0);
        break;
    }
    case AVH_ACT_EXPORT_LOGS: {
        /* ISC SYSTEM request, no payload and no asynchronous callback.
         * Only a queued request starts the boot-wide cooldown. */
        uint32_t now = stock_tick();
        if (state.export_sent && now - state.export_ms < EXPORT_COOLDOWN_MS)
            return 0xffu;
        linux_link_flush(now);
        uint32_t rc = stock_isc_send(0, 0xd1, 0, 0, 0);
        if (rc == 0) {
            state.export_sent = 1;
            state.export_ms = now;
        }
        return rc;
    }
    case AVH_ACT_SOURCE_OFF:
        if (arg <= 1 || arg > AVH_SYS_MAX || stock_front_source() != arg) return 0;
        if (b == AVH_ACT_RADIO_FM_STEP) {
            if (arg != AVH_SYS_RADIO || state.radio_settings_contact == UINT32_MAX ||
                !autoeq_idle() || !input_granted(arg) ||
                !radio_settings_live(arg, stock_radio_band_type(), stock_radio_subband())) return 0;
        } else if (b != 0 && (b != AVH_ACT_SYSTEM_INFO || !parked_action_eligible(arg))) return 0;
        stock_select_source(1, 0);
        break;
    case AVH_ACT_EQ_PRESET:
        return arg >= 36 && arg <= 48 && stock_audio_can_eq() == 1 ?
               stock_audio_cmd(arg, 0) : 0;
    default: return 0;
    }
    return 1;
}

static int local_media_keys(void) {
    int cp, aa;
    return avh_projection_state(&cp, &aa) && !cp && !aa &&
           !stock_ext_mode() && avh_overlay_state() == 0;
}

/* Called with the lease. Dequeue on the private stack, then drop the lease
 * around every stock command, including nested window transitions. Returns
 * with no lease. One command per drain bounds work and preserves queue order. */
__attribute__((noinline))
static void dispatch_native_actions(uint32_t now, uint32_t root) {
    struct native_action action;
    _Static_assert(offsetof(struct native_action, number) == offsetof(struct native_action, a) + 8,
                   "PIN transfer needs two adjacent little-endian words");
    uint8_t *payload = (uint8_t *)&action + offsetof(struct native_action, a);
    if (load(&state.selecting) || !grant_live(root) || owner() != root) {
        leave();
        return;
    }
    /* A bulk initializer pulls __aeabi_memclr8 into the freestanding ARM
     * link. Clear the fields explicitly, including the full dial buffer. */
    action.op = 0;
    action.a = action.b = 0;
    erase_dial(action.number);
    uint32_t selecting = state.want_select, source = state.select_source;
    uint32_t transport = state.want_transport && !selecting &&
                         state.transport_session == state.session &&
                         state.transport_source == state.source;
    uint32_t direction = state.direction_transport, sent = state.direction_ms;
    uint32_t cmd = state.transport_cmd, arg = state.transport_arg;
    uint32_t expected_front = state.transport_front;
    uint32_t radio_item = state.transport_radio_item;
    uint32_t expected_phone = state.transport_bt_generation;
    state.want_select = state.want_transport = 0;
    if (transport) source = state.source;
    if (!selecting && !transport &&
        (issue(TAKE_ACTION, now, 0, &action, 0, 0) < 0 || !action.op)) {
        erase_pin(payload);
        erase_dial(action.number);
        leave();
        return;
    }
    uint32_t focus = load(&state.focus);
    store(&state.selecting, 1);
    leave();

    /* Keep the PIN out of the ordinary action and diagnostic paths even
     * when a priority window interrupts the request after dequeue. */
    if (action.op == AVH_ACT_BT_DIAL) {
        perform_dial(&action, root, focus);
        store(&state.selecting, 0);
        return;
    }
    if (action.op == AVH_ACT_BT_PIN_SET) {
        perform_pin_change(payload, root, focus);
        store(&state.selecting, 0);
        return;
    }

    /* ISC reports success as zero. Log DAP only for actual send attempts
     * and keep a preempted export from appearing successful. */
    int log_sys_action = action.op != AVH_ACT_DAP_SYNC;
    uint32_t rc = action.op == AVH_ACT_EXPORT_LOGS ? 0xffu : 0u;
    if (action.op == AVH_ACT_BT_ANSWER || action.op == AVH_ACT_BT_HANGUP) {
        log_sys_action = 0;
        perform_call(&action, root, focus);
    } else if (action.op == AVH_ACT_BT_PAIR) {
        log_sys_action = 0;
        perform_pair(&action, root, focus);
    } else if (grant_live(root) && load(&state.focus) == focus && owner() == root && !phone_busy()) {
        /* Mirroring previews the Mac's controls without routing commands to
         * either the Mac or the emulated Pioneer Bluetooth stack. */
#ifdef AVH_VM_DISPLAY
        if ((selecting || transport) && source == MATERIAL_BLUETOOTH && word(VM_MEDIA_BASE))
            rc = AVH_SOURCE_STAY_IN_MATERIAL;
        else
#endif
        if (selecting)
            rc = avh_source_select(source);
        else if (transport) {
            if (direction && (now - sent > 500u || !local_media_keys()))
                rc = 0;
            else if (source == MATERIAL_RADIO)
                rc = avh_radio_transport(cmd, arg, expected_front, radio_item);
            else if (source != MATERIAL_BLUETOOTH ||
                (expected_phone && expected_phone == state.bt_generation &&
                 state.bt_audio && state.bt_occupied && read_bt_devices(0)))
                rc = avh_source_transport(source, cmd, arg, expected_front);
        } else if (!avh_source_interrupt_blocked(stock_front_source()))
            rc = perform_action(action.op, action.a, action.b, &log_sys_action);
    }
    if (!enter()) {
        store(&state.selecting, 0);
        return;
    }
    store(&state.selecting, 0);
    int leave_home = action.op == AVH_ACT_OPEN_PIONEER_SRC ||
                     (action.op == AVH_ACT_AV_OPEN && action.a == 1);
    if (leave_home && rc == AVH_SOURCE_DISPATCHED)
        state.av_explicit = 1;
    else if (rc && (selecting || action.op == AVH_ACT_DISC_OPEN || action.op == AVH_ACT_AV_OPEN ||
                    action.op == AVH_ACT_SOURCE_OFF)) {
        state.av_armed = 1;
        state.av_armed_ms = now;
    }
    if (selecting) {
        log_event(now, rc ? AVH_LOG_SOURCE_SELECT : AVH_LOG_SOURCE_REJECT,
                  source, rc, stock_front_source());
    } else if (transport) {
        log_event(now, AVH_LOG_TRANSPORT, cmd, source, arg);
    } else if (action.op <= AVH_ACT_ATT_TOGGLE) {
        log_event(now, AVH_LOG_VOLUME_CMD, action.op, rc, state.vol_last_packed & 0xff);
        state.volume_ms = now - VOLUME_POLL_MS;
    } else if (action.op == AVH_ACT_EXPORT_LOGS) {
        log_event(now, AVH_LOG_ISC_LOG_EXPORT, rc == 0, rc, 0);
    } else if (action.op == AVH_ACT_TA_SET || action.op == AVH_ACT_TA_STEP) {
        log_event(now, AVH_LOG_SOUND_CMD, action.op, action.a, rc);
        state.telemetry_ms = rc == 1 ? now : now - TELEMETRY_POLL_MS;
    } else if (action.op <= AVH_ACT_AUTOEQ || action.op == AVH_ACT_EQ_PRESET ||
               (action.op >= AVH_ACT_AUTOEQ_MEASURE && action.op <= AVH_ACT_LOAD_SOUND)) {
        log_event(now, AVH_LOG_SOUND_CMD, action.op, action.a, action.b);
    } else if (log_sys_action) {
        log_event(now, AVH_LOG_SYS_ACTION, action.op, action.a, rc);
    }
    if (ready() && load(&state.focus) == focus) {
        int handoff = selecting || leave_home;
        int dialog = action.op == AVH_ACT_AUTOEQ_MEASURE ||
                     action.op == AVH_ACT_OPEN_CAMERA || action.op == AVH_ACT_SYSTEM_INFO;
        if ((action.op >= AVH_ACT_AV_INPUT && action.op <= AVH_ACT_DEMO) ||
            (action.op >= AVH_ACT_DRIVER_SIDE && action.op <= AVH_ACT_KEY_MODE) ||
            (action.op >= AVH_ACT_KEY_TONE && action.op <= AVH_ACT_KEY_LEVEL) ||
            action.op == AVH_ACT_MIX_EFFECT || action.op == AVH_ACT_KEY_MEMO ||
            (action.op >= AVH_ACT_DVD_ASPECT && action.op <= AVH_ACT_DVD_MENU) ||
            (action.op >= AVH_ACT_RADIO_FM_STEP && action.op <= AVH_ACT_RADIO_NEWS) ||
            action.op == AVH_ACT_RADIO_PTY || action.op == AVH_ACT_WHEEL_ASSIGN ||
            action.op == AVH_ACT_WHEEL_SETUP || action.op == AVH_ACT_SCREEN_FIT ||
            action.op == AVH_ACT_GUIDANCE_STEP || action.op == AVH_ACT_GUIDANCE_MUTE ||
            action.op == AVH_ACT_CAM_EN || action.op == AVH_ACT_CAM_GUIDES ||
            action.op == AVH_ACT_CAM_POLARITY || action.op == AVH_ACT_CAM_SIGNAL ||
            action.op == AVH_ACT_OPEN_CAMERA || action.op == AVH_ACT_SYSTEM_INFO)
            state.telemetry_ms = now - TELEMETRY_POLL_MS;
        if ((handoff || dialog) && rc == AVH_SOURCE_DISPATCHED) {
            /* Stock dialogs resume their settings page. Projection and source
             * handoffs return to Home after a shorter stable ownership check. */
            state.return_home = RETURN_FAST_REENTRY | (handoff ? RETURN_TO_HOME : 0);
            store(&state.visible, 0);
            if (owner() != root || !back()) {
                store(&state.lost, 0);
                invalidate();
                release();
            } else {
                store(&state.lost, 1);
            }
        } else if (selecting || transport || action.op == AVH_ACT_SOURCE_OFF ||
                   action.op == AVH_ACT_FOLDER_STEP || action.op == AVH_ACT_DISC_OPEN ||
                   action.op == AVH_ACT_AV_OPEN) {
            /* Folder labels use a slower poll than track titles. Refresh
             * both on navigation, even when two files have identical tags. */
            if (action.op == AVH_ACT_FOLDER_STEP ||
                (transport && source == MATERIAL_USB &&
                 (cmd == MATERIAL_NEXT || cmd == MATERIAL_PREVIOUS)))
                state.telemetry_ms = now - TELEMETRY_POLL_MS;
            state.want_query = 1;
            sync_source_feedback(stock_tick(), root);
        }
    }
    leave();
}

/* Numeric history for the exported log. Task 31 only. */
static void note_diagnostics(uint32_t now) {
    uint32_t window = stock_window(), home = owner() != 0;
    uint32_t key = window | home << 31;
    if (key != state.noted_window) {
        state.noted_window = key;
        log_event(now, AVH_LOG_WINDOW, (uint8_t)home, 0, window);
    }
    if (state.initial_grant_shown && now - state.noted_wheel_ms >= 5000u) {
        state.noted_wheel_ms = now;
        uint32_t source = stock_radio_setting(81), family = stock_radio_setting(82);
        uint32_t model = (uint32_t)input_model();
        uint32_t wheel = 1u << 24 | model << 16 | (family & 255u) << 8 | (source & 255u);
        if (wheel != state.noted_wheel) {
            state.noted_wheel = wheel;
            log_event(now, AVH_LOG_STEERING, (uint8_t)source, (uint8_t)family, model);
        }
    }
    if (state.frames && now - state.frames_ms >= 2000u) {
        uint32_t copy = state.frame_copy_ms > 0xffffu ? 0xffffu : state.frame_copy_ms;
        uint32_t draw = state.frame_draw_ms > 0xffffu ? 0xffffu : state.frame_draw_ms;
        log_event(now, AVH_LOG_FRAMES, state.frames, state.frame_worst, copy | draw << 16);
        uint32_t put = state.frame_put_ms > 0xfffu ? 0xfffu : state.frame_put_ms;
        uint32_t wait = state.frame_wait_ms > 0xfffu ? 0xfffu : state.frame_wait_ms;
        /* 1792 tiles make a screen. Count up, there is no hardware divider. */
        uint32_t share = 0, step = state.frames * 18u;
        for (uint32_t left = state.frame_tiles; share < 100u && left >= step; left -= step)
            ++share;
        log_event(now, AVH_LOG_COPY, state.frame_direct, state.frame_exchanged,
                  put | wait << 12 | share << 24 |
                      (state.fb_off ? 1u << 31 : 0u));
        state.frames_ms = now;
        state.frames = state.frame_worst = 0;
        state.frame_direct = state.frame_exchanged = 0;
        state.frame_copy_ms = state.frame_draw_ms = 0;
        state.frame_put_ms = state.frame_wait_ms = state.frame_tiles = 0;
    }
    if (!pioneer_return_offered())
        return;
    uint32_t tainted = load(&state.tainted) != 0;
    if (state.button_result != state.button_noted) {
        state.button_noted = state.button_result;
        log_event(now, AVH_LOG_BUTTON, state.button_result, (uint8_t)(tainted | home << 1),
                  state.button_tries);
    }
    /* A still expanded AV menu may not redraw again once 0xa048ab84 rises.
     * Ask for a few more frames until the return button has reached one. */
    if (!pioneer_pill_eligible()) {
        state.button_tries = 0;
        if (state.button_result == 1u)
            state.button_result = 2u;
    } else if (state.button_result != 1u && state.button_tries < 10u &&
               now - state.button_retry_ms >= 200u) {
        state.button_retry_ms = now;
        ++state.button_tries;
        invalidate();
    }
}

/* Record why Material is not opening while Pioneer Home stays up, once per
 * reason. Service reads match the guard that is holding it back. */
static void note_wait(uint32_t now) {
    uint8_t reason = WAIT_NONE;
    uint32_t value = 0;
    if (!load(&state.focus) && !state.pioneer_mode && stock_window() == HOME_ID) {
        if (!owner()) {
            reason = WAIT_OWNER;
            value = (word(REDRAW_INHIBIT) != 0) | (uint32_t)camera_priority() << 1 |
                    (word(0xa018b2ac) & 255u) << 8;
        } else if (!back()) {
            reason = WAIT_DISPLAY;
            value = word(0xa0641dac);
        } else if (load(&state.lost) || load(&state.tainted)) {
            reason = WAIT_REDRAW;
            value = load(&state.lost) | (load(&state.tainted) != 0) << 1;
        } else if (load(&state.initial_grant_shown)) {
            if (phone_busy())
                reason = WAIT_CALL;
            else if (avh_source_interrupt_blocked(stock_front_source()))
                reason = WAIT_PRIORITY;
        }
    }
    if (reason != state.wait_reason) {
        state.wait_reason = reason;
        state.wait_since = now;
    } else if (reason && reason != state.wait_noted && now - state.wait_since >= WAIT_NOTE_MS &&
               state.wait_notes < WAIT_NOTES_MAX) {
        state.wait_noted = reason;
        ++state.wait_notes;
        linux_link_note(LINK_TAG_WAIT, reason, 0, value);
    }
    if (load(&state.focus)) state.wait_noted = WAIT_NONE;
}

/* Hidden Material does not poll telemetry. If the user changes the stock
 * speaker filters or alignment, stop the overlapping Linux stage. Preserve
 * other edits. A failed write keeps the previous request for the next poll. */
static void check_hidden_music(uint32_t now) {
    if (!((state.music_bits >> 15) || (state.music_pair >> 8)) ||
        now - state.music_checked < TELEMETRY_POLL_MS) return;
    state.music_checked = now;
    uint32_t bits = state.music_bits, pair = state.music_pair;
    gate_music(&bits, &pair);
    if (bits != state.music_bits || pair != state.music_pair) {
        int logged = 0;
        perform_action(AVH_ACT_DAP_SYNC, (int32_t)bits, (int32_t)pair, &logged);
    }
}

/* Loads once Material has started and saves later edits, shown or hidden. */
static void sync_preferences(uint32_t now) {
    if (!state.started || load(&state.disabled) || load(&state.bypass))
        return;
    prefs_poll(now);
    if (prefs_unapplied() && !load(&state.pressed) && !state.pending)
        (void)issue(PREFS, now, 0, 0, 0, 0);
}

/* Source screens that replace Home on their own after a switch, from the
 * stock table at 0x20ce28c4. Material has a player for each of them. Screens
 * that can show video come back to Home only after a choice made in Material. */
static int keep_home_window(uint32_t window, int chosen) {
    switch (window) {
    case AVH_WIN_BTAUDIO: case AVH_WIN_RADIO: case AVH_WIN_USB_AUDIO: case AVH_WIN_SOURCE_OFF:
        return 1;
    case AVH_WIN_DISC:
        return chosen || stock_disc_form() == 2 || stock_disc_form() == 14;
    case AVH_WIN_AUX: case AVH_WIN_USB_VIDEO:
        return chosen;
    default:
        return 0;
    }
}

/* Once Material has been shown, only its Pioneer buttons leave it for a stock
 * source screen. The switch itself is asynchronous: stock opens the matching
 * window later and destroys Home with it. Ask for Home the way those screens
 * do themselves (0x20404b80). Camera, calls, projection, alerts and every
 * other window keep the display. Call without the lease. */
static void keep_home(uint32_t now) {
    if (!ready() || load(&state.bypass) || !load(&state.initial_grant_shown))
        return;
    if (state.av_armed && now - state.av_armed_ms > HOME_ARMED_MS)
        state.av_armed = 0;
    if (load(&state.focus)) {
        if (load(&state.visible))
            state.av_explicit = state.home_tries = 0;
        return;
    }
    if (state.pioneer_mode || state.av_explicit || state.home_tries >= HOME_TRIES ||
        (state.home_tries && now - state.home_ms < HOME_RETRY_MS))
        return;
    uint32_t window = stock_window();
    if (!keep_home_window(window, state.av_armed) || word(REDRAW_INHIBIT) || camera_priority())
        return;
    uint32_t front = stock_front_source();
    if (phone_busy() || stock_ext_mode() || avh_overlay_state() ||
        avh_source_interrupt_blocked(front))
        return;
    ++state.home_tries;
    state.home_ms = now;
    state.return_home |= RETURN_FAST_REENTRY | RETURN_RESTORED;
    linux_link_note(LINK_TAG_HOME, (uint8_t)window, state.home_tries, front);
    stock_win_open(AVH_WIN_HOME, AVH_WIN_EMPTY, 0, 0);
}

static uintptr_t present_flush_target(void);

/* Coalesce this drain's draws into one presentation after native actions.
 * Avoid waiting for a stock Home repaint while we own the inactive slot.
 * Never hold the canvas lease while waiting for the graphics semaphore. */
static void show_frame(void) {
    if (!state.drawn)
        return;
    state.drawn = 0;
    if (!ready())
        return;
    if (enter()) {
        int pending = state.pending;
        state.flush_dst = present_flush_target();
        leave();
        if (!pending)
            return;
        if (state.flush_dst) {
            store(&state.flush_task, word(CURRENT_TASK));
            (void)stock_gfx_flush();
            store(&state.flush_task, 0u);
            if (!state.flush_dst)
                return; /* The presenter confirmed the flip. */
        }
    }
    if (!word(REDRAW_INHIBIT))
        invalidate();
}

/* Called on task 31 after each ordinary message. The original event drain
 * still handles source, priority, popup, camera and update transitions. */
uint32_t avh_drain(void) {
    uint32_t result = stock_drain();
    if (reserved()) pair_watch(stock_tick());
    if (!ready()) {
        if (reserved() && load(&state.tainted) && load(&state.lost) &&
            !word(REDRAW_INHIBIT) && back()) {
            store(&state.lost, 0);
            invalidate();
        }
        if (reserved() && linux_link_busy()) linux_link_poll(stock_tick());
        return result;
    }
    if (!enter()) {
        /* A missed drain can hide hang-up followed by ringing on the same
         * handset. Require a new touch and token after any such gap. */
        store(&state.call_gap, 1);
        return result;
    }
    uint32_t osd, root = owner_continuity(&osd);
    uint32_t now = stock_tick();
    uint32_t focus = load(&state.focus);
    if (!focus && !load(&state.bypass)) check_hidden_music(now);
    note_diagnostics(now);
    note_wait(now);
    /* Material's telemetry drains the Linux log only while it is shown. */
    if (!focus && !load(&state.disabled))
        linux_link_poll(now);
    if (!load(&state.bypass) && state.pioneer_pill_down && (!root || !pioneer_pill_root()))
        state.pioneer_pill_cancel = 1;
    if (load(&state.bypass)) {
        abandon(OFF_HOLD, state.early_last - state.early_since);
    } else if (state.pioneer_mode) {
        if (!root) state.pioneer_left_home = 1;
    } else if (load(&state.lost) || !root || !back() || (focus && load(&state.root) != root)) {
        uint32_t tainted = load(&state.tainted);
        uint32_t was_lost = load(&state.lost);
        uint32_t inhibited = word(REDRAW_INHIBIT);
        if (focus) {
            if (!inhibited) {
                store(&state.lost, 0);
                invalidate();
            } else {
                store(&state.lost, tainted ? 1u : 0u);
            }
            state.taint_inval = tainted ? 1u : 0u;
            release_interrupted();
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
    } else if (!focus && !load(&state.tainted) && load(&state.initial_grant_shown) &&
               (phone_busy() || avh_source_interrupt_blocked(stock_front_source()))) {
        /* Stock can put Home back on top before a call/lock has cleared. */
        state.tracking = 0;
    } else if (!focus) {
        if (load(&state.tainted)) {
            /* Keep state.arena untouched while a tainted back slot awaits
             * bounded restore or clean stock redraw in avh_present(). Request
             * one full stock invalidation (honoring redraw inhibit) without
             * looping. */
            state.tracking = 0;
            if (!state.taint_inval && !word(REDRAW_INHIBIT)) {
                state.taint_inval = 1u;
                invalidate();
            }
        } else {
            state.taint_inval = 0u;
            if (!state.tracking || load(&state.root) != root) {
                store(&state.root, root);
                state.tracking = 1;
                state.origin = now;
            } else if (now - state.origin >=
                       ((state.return_home & RETURN_RESTORED) ? RESTORE_GRACE_MS :
                        (state.return_home & RETURN_FAST_REENTRY) ? FAST_GRACE_MS : STOCK_GRACE_MS)) {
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
                    abandon(OFF_MEMORY, word(0xa06481c8));
                else {
                    uint32_t lights = avh_light_illumination();
                    uint32_t local = avh_clock_read(&state.clock, now);
                    store(&state.root, root);
                    if (issue_open(now, lights, local) >= 0) {
                        state.light.last_lights = (uint8_t)lights;
                        state.clock_sampled = 1;
                        state.clock_sample_ms = now;
                        avh_sound_request_seed();
                        log_event(now, AVH_LOG_OPEN, state.page, state.source, load(&state.focus));
                    }
                }
            }
        }
    } else if (state.pending && now - state.since >= PRESENT_TIMEOUT_MS) {
        /* HIDE drops the PIN editor. run_request checks the stack guard
         * before entering Rust. A timeout alone need not leave secrets. */
        release();
        abandon(OFF_PRESENT, now - state.since);
    } else {
        int asked = pair_changed(now);
        if (call_changed(now) || asked || osd || load(&state.cancel)) {
            cancel_contact(now);
            clear_contacts();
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
            abandon(OFF_HOLD, state.early_last - state.early_since);
        } else if (load(&state.focus) &&
                   (load(&state.lost) || owner_continuity(0) != load(&state.root) || !back())) {
            store(&state.lost, 0);
            invalidate();
            release_interrupted();
        }
    }
    clear_contacts();
    sync_preferences(now); /* Issue Rust calls while we still hold the lease. */
    dispatch_native_actions(now, root);
    keep_home(now);
    show_frame();
    return result;
}

/* The stock Left/Right handlers belong to the source window, which is
 * absent on Home. Claim only a fresh down on a confirmed Material route.
 * The producer at 0x204607f0 supplies elapsed time in y. Keep repeats and
 * the matching up together even if a priority window takes over mid-hold. */
static int direction_key(const struct event *msg) {
    uint8_t mask = msg->x == 8 ? 1 : 2;
    if (state.claimed_directions & mask) {
        /* A zero-duration down starts a new press even after a lost up. */
        if (msg->kind == 5 && msg->y) return 1;
        state.claimed_directions &= ~mask;
        if (msg->kind == 6) return 1;
    }
    if (msg->kind != 5 || msg->y || !enter()) return 0;
    uint32_t source = state.source, front = state.last_fb_front;
    uint32_t cmd = 0;
    if (source == MATERIAL_RADIO && front == AVH_SYS_RADIO &&
        (state.last_fb_caps & MATERIAL_CAN_SCAN))
        cmd = msg->x == 8 ? MATERIAL_SCAN_DOWN : MATERIAL_SCAN_UP;
    else if ((state.last_fb_caps & MATERIAL_CAN_SKIP) &&
             ((source == MATERIAL_BLUETOOTH && front == AVH_SYS_BTAUDIO &&
               state.last_fb_bt_generation && state.last_fb_bt_generation == state.bt_generation) ||
              (source == MATERIAL_USB && (front == AVH_SYS_USB || front == AVH_SYS_DISC))))
        cmd = msg->x == 8 ? MATERIAL_PREVIOUS : MATERIAL_NEXT;
    if (cmd && state.session && state.session == state.last_fb_session &&
        source == state.last_fb_source && !state.want_select && !state.want_transport &&
        !state.claimed && !state.queued && !load(&state.pressed) && !load(&state.selecting) &&
        grant_live(owner()) && !phone_busy() && local_media_keys() && avh_media_route_live(front)) {
        queue_transport(source, state.session, cmd, 0, state.last_fb_item);
        state.direction_transport = 1;
        state.direction_ms = stock_tick();
        state.claimed_directions |= mask;
    }
    leave();
    return (state.claimed_directions & mask) != 0;
}

/* Pioneer Home keeps every touch before the first Material frame. A tap or
 * drag restarts the wait for an idle Home, so Material never appears under
 * a finger. Only one contact held for RECOVERY_HOLD_MS opts out for the boot. */
static void early_touch(uint32_t now, uint32_t kind, uint32_t root, const struct event *msg) {
    if (state.pioneer_mode || load(&state.initial_grant_shown) || load(&state.bypass)) {
        state.early_down = 0;
        return;
    }
    if (state.early_down && now - state.early_last > TOUCH_GAP_MS)
        state.early_down = 0;
    if (!state.early_down) {
        if (!root || kind == 1)
            return;
        state.early_down = 1;
        state.early_since = now;
        if (!state.deferred) /* Once per boot. Ghost contacts show here too. */
            linux_link_note(LINK_TAG_WAIT, WAIT_TOUCH, 0,
                            ((uint32_t)msg->x & 0xffffu) << 16 | ((uint32_t)msg->y & 0xffffu));
        state.deferred = 1;
    }
    state.early_last = now;
    state.tracking = 0;
    if (kind == 1)
        state.early_down = 0;
    else if (now - state.early_since >= RECOVERY_HOLD_MS)
        store(&state.bypass, 1);
    if (load(&state.focus)) {
        /* Opened but not shown yet. Withdraw it until Home is idle again. */
        store(&state.visible, 0);
        store(&state.lost, 1);
    }
}

/* The stock 16-byte message already includes the compact panel's +20 X
 * correction. Forward hardware keys, timers, calls and all service messages. */
uint32_t avh_dispatch(uint32_t ctx, const struct event *msg) {
    /* Kind 0x15 is Pioneer's system event: code in x, payload pointer in y.
     * Observe artwork announcements and forward them untouched. */
    if (!ctx && msg && msg->kind == 0x15 && !msg->target &&
        (msg->x == AVH_ART_USB_EVENT || msg->x == AVH_ART_IPOD_EVENT) &&
        ready() && !load(&state.bypass) && !load(&state.lost) &&
        load(&state.visible) && state.source == MATERIAL_USB && state.session &&
        stock_front_source() == AVH_SYS_USB) {
        avh_art_event((uint32_t)msg->x, (const void *)(uintptr_t)(uint32_t)msg->y, state.session);
        state.want_query = 1;
    }
    /* Hardware key codes, for steering reports. Repeats are folded. */
    if (!ctx && msg && (msg->kind == 5 || msg->kind == 6) && ready()) {
        uint32_t code = (uint32_t)msg->x, id = code << 8 | msg->kind, now = stock_tick();
        if (id != state.noted_key || now - state.noted_key_ms >= 1000u) {
            state.noted_key = id;
            state.noted_key_ms = now;
            log_event(now, AVH_LOG_KEY, (uint8_t)msg->kind, msg->target != 0, code);
        }
    }
    if (!ctx && msg && !msg->target && (msg->kind == 5 || msg->kind == 6) &&
        (msg->x == 8 || msg->x == 9) && reserved() && direction_key(msg))
        return 0;
    if (!ctx && msg && !msg->target && (msg->kind == 5 || msg->kind == 6) &&
        ready() && !load(&state.bypass)) {
        if (msg->kind == 5 && msg->x == 14 && msg->y >= 1000 && pioneer_return_offered()) {
            /* Short HOME taps belong to Pioneer so navigating Pioneer Home/AV
             * never bounces back to Material. Holding HOME (>=1s) or tapping
             * the touchscreen Material UI pill returns to Material. */
            uint32_t home = pioneer_return_root();
            if (home) {
                return_from_pioneer(stock_tick(), home, 0);
                return 0;
            }
        } else if (load(&state.focus) && (msg->x == 3 || msg->x == 4 || msg->x == 5 ||
                                          msg->x == 15 || msg->x == 16 || msg->x == 62)) {
            /* Stock key table 0xbbd7cc: volume -/+, ATT, rotary -/+, mute.
             * Expedite the next readback. Forward press, repeats and release
             * unchanged so stock retains its source, routing and call guards. */
            state.volume_key = 1;
        } else if (load(&state.focus) && (msg->x == 1 || msg->x == 8 || msg->x == 9 ||
                                          msg->x == 66 || msg->x == 67)) {
            /* Unclaimed keys still need prompt readback from stock. */
            state.want_query = 1;
        }
    }
    if (ctx || !msg || msg->target || msg->kind > 2 || !reserved())
        return stock_dispatch(ctx, msg);
    uint32_t kind = msg->kind;
    uint32_t now = stock_tick();
    if (state.pioneer_pill_down && now - state.pioneer_pill_ms > 3000u)
        state.pioneer_pill_down = 0;
    if (state.pioneer_pill_down) {
        if (kind == 1) {
            uint32_t home = state.pioneer_pill_cancel ? 0 : pioneer_pill_root();
            state.pioneer_pill_down = 0;
            if (home && msg->x >= PILL_X - 10 && msg->x < PILL_X + PILL_W + 10 &&
                msg->y >= PILL_Y - 10 && msg->y < PILL_Y + PILL_H + 10) {
                return_from_pioneer(now, home, 1);
            }
        } else {
            if (!pioneer_pill_root()) state.pioneer_pill_cancel = 1;
            state.pioneer_pill_ms = now;
        }
        return 0;
    }
    if (kind == 0 && pioneer_pill_root() &&
        msg->x >= PILL_X - 6 && msg->x < PILL_X + PILL_W + 6 &&
        msg->y >= PILL_Y - 6 && msg->y < PILL_Y + PILL_H + 6) {
        state.pioneer_pill_down = 1;
        state.pioneer_pill_cancel = 0;
        state.pioneer_pill_ms = now;
        return 0;
    }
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
    if (focus && root != sroot && owner_continuity(0) == sroot) {
        store(&state.cancel, 1);
        return continuation ? 0 : stock_dispatch(ctx, msg);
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
    early_touch(now, kind, root, msg);
    return stock_dispatch(ctx, msg);
}

#include "present.h"

#ifdef AVH_VM_DISPLAY
/* Only the VM linker provides this device. The physical build never
 * references this register or links a display-accelerated archive. */
void avh_vm_draw(const int32_t *command) {
    *(volatile uintptr_t *)0x111000u = (uintptr_t)command;
}

/* Desktop board only. SDL has its own display plane. The VM invokes this
 * synchronously at idle once per refresh and reads the returned RGBA surface
 * before resuming the CPU. Never expose a frame over a factory window. */
uintptr_t avh_vm_refresh(void) {
    if (!ready() || !enter())
        return 0;
    uintptr_t pixels = 0;
    if (!load(&state.lost) && !load(&state.bypass) && load(&state.focus) &&
        state.pixels && back() && owner_continuity(0) == load(&state.root) && load(&state.root)) {
        if (state.anim_armed && state.anim_active && !load(&state.pressed) &&
            !state.pending && issue(ANIM, stock_tick(), 0, 0, 0, 0) < 0) {
            leave();
            return 0;
        }
        state.pending = 0;
        store(&state.initial_grant_shown, 1u);
        store(&state.ever_visible, 1u);
        store(&state.visible, 1u);
        pixels = (uintptr_t)state.pixels;
    }
    leave();
    return pixels;
}
#endif
