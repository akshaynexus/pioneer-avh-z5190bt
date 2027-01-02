/* Native source-selection and playback binding for the
 * AVH-Z5190BT CVJ2791-G India 8.11 cooperative Home controller.
 *
 * Call only from the UI task (task 31) on its stock stack, never from an
 * interrupt handler, the graphics task, or the private Rust stack. Absolute
 * stock function addresses belong in controller.ld. No peripheral, register,
 * flash, pairing, activation, camera, or service-mode writes.
 *
 * AVH_SOURCE_DISPATCHED means only that a bounded stock UI request was
 * submitted after eligibility checks passed; it never affirms on-device switch
 * completion. Actual source and projection state come only from subsequent
 * stock readback. */
#ifndef AVH811_SOURCES_H
#define AVH811_SOURCES_H

#include "../material_home.h"
#include "bridge.h"

#ifdef __cplusplus
extern "C" {
#endif

_Static_assert(sizeof(uintptr_t) == 4 && sizeof(struct material_now) == 256, "ARM32 ABI mismatch");
_Static_assert(sizeof(struct material_now_with_album) == 352, "Bluetooth playback ABI mismatch");

enum avh_source_result {
    AVH_SOURCE_UNAVAILABLE = 0,
    /* Stock UI request submitted; does not confirm on-device transition. */
    AVH_SOURCE_DISPATCHED = 1,
    AVH_SOURCE_STAY_IN_MATERIAL = 2
};

enum avh_stock_ids {
    AVH_WIN_AAP_MODE = 0,
    AVH_WIN_AUX = 3,
    AVH_WIN_APPRADIO = 4,
    AVH_WIN_NAVI = 5,
    AVH_WIN_BTAUDIO = 6,
    AVH_WIN_SYS_PRIORITY = 16,
    AVH_WIN_CAMERA = 17,
    AVH_WIN_CAM_VIEW = 18,
    AVH_WIN_CARPLAY = 20,
    AVH_WIN_POWER_OFF = 32,
    AVH_WIN_SOURCE_OFF = 33,
    AVH_WIN_DISC = 39,
    AVH_WIN_FLAP = 42,
    AVH_WIN_HOME = 43,
    AVH_WIN_ALERT = 72,
    AVH_WIN_PROHIBITION = 74,
    AVH_WIN_PROHIBITION_SUB = 75,
    AVH_WIN_PROHIBITION_WARN = 76,
    AVH_WIN_RADIO = 81,
    AVH_WIN_USB_AUDIO = 91,
    AVH_WIN_USB_VIDEO = 92,
    AVH_WIN_IDL_LOCK = 103,
    AVH_WIN_EMPTY = 110,

    AVH_SYS_MIN = 1,
    AVH_SYS_RADIO = 2,
    AVH_SYS_DISC = 6,
    AVH_SYS_TEL_INTERRUPT = 7,
    AVH_SYS_AV = 13,
    AVH_SYS_AUX = 14,
    AVH_SYS_USB = 16,
    AVH_SYS_BTAUDIO = 22,
    AVH_SYS_MAX = 34,

    AVH_REQ_RADIO = 5,
    AVH_REQ_DISC = 6,
    AVH_REQ_AV = 9,
    AVH_REQ_AUX = 10,
    AVH_REQ_USB = 11,
    AVH_REQ_BTAUDIO = 15,

    AVH_EXT_APPRADIO = 2,
    AVH_EXT_CARPLAY = 3,
    AVH_EXT_AAP = 4,
    AVH_EXT_MAX = 4,

    AVH_USB_DEV_MAX = 4,
    AVH_BT_AUDIO_ENABLED = 2,
    AVH_SOURCE_SLOTS = 18
};

/* Stock UI and status-manager entry points (resolved in controller.ld). */
extern uint32_t stock_window(void);
extern uint32_t stock_front_source(void);
extern void stock_source_list(uint8_t dst[AVH_SOURCE_SLOTS]);
extern uint32_t stock_source_masks(uint8_t avail[4], uint8_t alt[4]);
extern void stock_select_source(uint32_t req_code, uint32_t param);
extern uint32_t stock_win_exists(uint32_t win_id);
extern void stock_win_open(uint32_t win_id, uint32_t close_id, uint32_t p2, uint32_t p3);
extern void stock_win_close(uint32_t win_id, uint32_t param);
extern uint32_t stock_carplay_active(void);
extern uint32_t stock_carplay_interrupt(void);
extern uint32_t stock_aap_connected(void);
extern uint32_t stock_aap_allowed(void);
extern void stock_aap_show(uint32_t mode);
extern uint32_t stock_aap_interrupt(void);
extern uint32_t stock_bt_audio_setting(void);
extern uint32_t stock_usb_device_type(void);
extern uint32_t stock_ext_mode(void);
extern uint32_t stock_idl_state(void);

/* Read-only playback status getters (resolved in controller.ld). */
extern uint32_t stock_radio_band_type(void);
extern uint32_t stock_radio_subband(void);
extern void stock_radio_freq(uint8_t digits[6], uint8_t *dot_pos, uint8_t *flag);
extern void stock_radio_ps(uint8_t ps[8]);
extern uint32_t stock_radio_pty(void);
extern uint32_t stock_bt_connected(void);
extern uint32_t stock_bt_play_state(void);
extern const uint8_t *stock_bt_title(void);
extern const uint8_t *stock_bt_artist(void);
extern const uint8_t *stock_bt_album(void);
extern uint32_t stock_usb_media_type(void);
extern uint32_t stock_usb_play_state(uint32_t media_type);

extern int32_t stock_bt_elapsed(void);
extern int32_t stock_bt_total(void);
extern uint32_t stock_bt_repeat(void);
extern uint32_t stock_bt_shuffle(void);
extern uint32_t stock_btaudio_cmd(uint32_t op);
extern uint32_t stock_radio_cmd(uint32_t op, uint32_t arg);
extern void stock_radio_presets(uint8_t *buf);
extern const uint8_t *stock_bt_control_bank(void);
extern uint32_t stock_usb_cmd(uint32_t op, uint32_t arg);
extern const uint8_t *stock_usb_elapsed_min(uint32_t type);
extern const uint8_t *stock_usb_elapsed_sec(uint32_t type);
extern const uint8_t *stock_usb_total_min(uint32_t type);
extern const uint8_t *stock_usb_total_sec(uint32_t type);

/* The shared Disc/USB text bank uses 74-byte rows, unlike AVRCP. */
struct stock_text {
    uint8_t state, charset, reserved;
    uint8_t text[64], tail[7];
};
_Static_assert(sizeof(struct stock_text) == 74, "stock text row");
extern const struct stock_text *stock_usb_title(void);
extern const struct stock_text *stock_usb_artist(void);
extern const struct stock_text *stock_usb_album(void);
extern const struct stock_text *stock_usb_folder(void);
extern const struct stock_text *stock_usb_filename(void);
extern uint32_t stock_usb_repeat(uint32_t type);
extern uint32_t stock_usb_shuffle(uint32_t type);
extern uint32_t stock_disc_form(void);
extern uint32_t stock_disc_state(void);
extern const struct stock_text *stock_disc_text(uint32_t form, uint32_t row);
extern uint32_t stock_disc_cmd(uint32_t op, uint32_t arg);
extern uint32_t stock_disc_repeat(void);
extern uint32_t stock_disc_shuffle(void);

static inline void avh_zero_bytes(uint8_t *dst, size_t len) {
    for (size_t i = 0; i < len; ++i)
        dst[i] = 0;
}

static inline uint32_t avh_fnv1a_byte(uint32_t hash, uint8_t b) {
    return (hash ^ (uint32_t)b) * 16777619u;
}

static inline uint32_t avh_fnv1a_u32(uint32_t hash, uint32_t v) {
    hash = avh_fnv1a_byte(hash, (uint8_t)(v & 0xffu));
    hash = avh_fnv1a_byte(hash, (uint8_t)((v >> 8) & 0xffu));
    hash = avh_fnv1a_byte(hash, (uint8_t)((v >> 16) & 0xffu));
    return avh_fnv1a_byte(hash, (uint8_t)((v >> 24) & 0xffu));
}

static inline uint32_t avh_fnv1a_text(uint32_t hash, const uint8_t *s, size_t max_len) {
    for (size_t i = 0; i < max_len && s[i] != 0; ++i)
        hash = avh_fnv1a_byte(hash, s[i]);
    return avh_fnv1a_byte(hash, 0xffu);
}

static inline int avh_source_configured(uint8_t sys_src) {
    if (sys_src < AVH_SYS_MIN || sys_src > AVH_SYS_MAX)
        return 0;
    uint8_t list[AVH_SOURCE_SLOTS];
    avh_zero_bytes(list, sizeof list);
    stock_source_list(list);
    for (unsigned i = 0; i < AVH_SOURCE_SLOTS; ++i) {
        if (list[i] == 0)
            break;
        if (list[i] == sys_src)
            return 1;
    }
    return 0;
}

/* Verify status-manager display context is initialized and in domain. */
static inline int avh_source_initialized(uint32_t *front_out, uint8_t avail[4], uint8_t alt[4]) {
    uint32_t cur = stock_front_source();
    if (cur < AVH_SYS_MIN || cur > AVH_SYS_MAX)
        return 0;
    avh_zero_bytes(avail, 4u);
    avh_zero_bytes(alt, 4u);
    if (stock_source_masks(avail, alt) != 2u)
        return 0;
    *front_out = cur;
    return 1;
}

/* Fail closed whenever any priority UI window (camera, prohibition, alert,
 * motorized flap, power-off, or system-priority dialog) is present or reports
 * an out-of-domain existence code. */
static inline int avh_source_priority_blocked(void) {
    static const uint32_t priority_wins[] = {
        AVH_WIN_SYS_PRIORITY, AVH_WIN_CAMERA, AVH_WIN_CAM_VIEW, AVH_WIN_POWER_OFF,
        AVH_WIN_FLAP,         AVH_WIN_ALERT,      AVH_WIN_PROHIBITION,
        AVH_WIN_PROHIBITION_SUB, AVH_WIN_PROHIBITION_WARN
    };
    for (unsigned i = 0; i < sizeof priority_wins / sizeof priority_wins[0]; ++i) {
        if (stock_win_exists(priority_wins[i]) != 0u)
            return 1;
    }
    return 0;
}

static inline int avh_source_idl_locked(void) {
    uint32_t ex = stock_win_exists(AVH_WIN_IDL_LOCK);
    if (ex > 1u)
        return 1;
    if (ex == 0u)
        return 0;
    return stock_idl_state() >= 2u;
}

/* Unified call, speech, transition-lock, and priority-window guard applied to
 * every source including wired CarPlay and Android Auto. */
static inline int avh_source_interrupt_blocked(uint32_t cur) {
    if (cur == AVH_SYS_TEL_INTERRUPT)
        return 1;
    if (stock_carplay_interrupt() != 0u)
        return 1;
    if (stock_aap_interrupt() != 0u)
        return 1;
    if (avh_source_idl_locked())
        return 1;
    return avh_source_priority_blocked();
}

/* Validate wired projection flags and external-mode consistency. Rejects
 * out-of-domain, dual-active, or contradictory external-mode states. */
static inline int avh_projection_state(int *cp_out, int *aa_out) {
    *cp_out = 0;
    *aa_out = 0;
    uint32_t cp = stock_carplay_active();
    uint32_t aa = stock_aap_connected();
    uint32_t ext = stock_ext_mode();
    /* CarPlay starts at 3 and passes through 2 during teardown. */
    if (cp > 3u || aa > 1u || ext > AVH_EXT_MAX)
        return 0;
    if (cp == 1u && aa == 1u)
        return 0;
    if (ext == AVH_EXT_CARPLAY && cp != 1u)
        return 0;
    if (ext == AVH_EXT_AAP && aa == 0u)
        return 0;
    if (cp == 1u && ext == AVH_EXT_AAP)
        return 0;
    if (aa == 1u && ext == AVH_EXT_CARPLAY)
        return 0;
    *cp_out = (cp == 1u);
    *aa_out = (aa == 1u);
    return 1;
}

/* Check Pioneer's stock eligibility, priority, and lockout rules for a
 * Material Home source. Fails closed (returns 0) on unknown, unconfigured,
 * uninitialized, ambiguous, priority-blocked, call/speech-interrupted, or
 * disconnected sources. */
static inline int avh_source_eligible(uint32_t source) {
    uint32_t cur = 0u;
    uint8_t avail[4];
    uint8_t alt[4];
    if (!avh_source_initialized(&cur, avail, alt))
        return 0;
    if (avh_source_interrupt_blocked(cur))
        return 0;

    int cp = 0;
    int aa = 0;
    if ((source == MATERIAL_CARPLAY || source == MATERIAL_ANDROID_AUTO) &&
        !avh_projection_state(&cp, &aa))
        return 0;

    switch (source) {
    case MATERIAL_CARPLAY:
        return cp;
    case MATERIAL_ANDROID_AUTO:
        return aa && stock_aap_allowed() == 1u;
    case MATERIAL_BLUETOOTH:
        return avh_source_configured(AVH_SYS_BTAUDIO) &&
               stock_bt_audio_setting() == AVH_BT_AUDIO_ENABLED &&
               ((avail[2] >> 4) & 1u) != 0u;
    case MATERIAL_RADIO:
        return avh_source_configured(AVH_SYS_RADIO) &&
               ((avail[0] >> 6) & 1u) != 0u;
    case MATERIAL_USB: {
        uint32_t udev = stock_usb_device_type();
        return avh_source_configured(AVH_SYS_USB) &&
               udev <= AVH_USB_DEV_MAX &&
               ((avail[1] >> 1) & 1u) != 0u;
    }
    case MATERIAL_AUX:
        return avh_source_configured(AVH_SYS_AUX) &&
               ((avail[1] >> 3) & 1u) != 0u;
    default:
        return 0;
    }
}

/* Returns 1 if the AV source's stock window exists, 0 if absent, -1 on
 * out-of-domain response (fail closed). */
static inline int avh_source_window_state(uint32_t source) {
    uint32_t e0 = 0u;
    uint32_t e1 = 0u;
    switch (source) {
    case MATERIAL_BLUETOOTH:
        e0 = stock_win_exists(AVH_WIN_BTAUDIO);
        return e0 > 1u ? -1 : (int)e0;
    case MATERIAL_RADIO:
        e0 = stock_win_exists(AVH_WIN_RADIO);
        return e0 > 1u ? -1 : (int)e0;
    case MATERIAL_USB:
        e0 = stock_win_exists(AVH_WIN_USB_AUDIO);
        e1 = stock_win_exists(AVH_WIN_USB_VIDEO);
        if (e0 > 1u || e1 > 1u)
            return -1;
        return (e0 == 1u || e1 == 1u) ? 1 : 0;
    case MATERIAL_AUX:
        e0 = stock_win_exists(AVH_WIN_AUX);
        return e0 > 1u ? -1 : (int)e0;
    default:
        return -1;
    }
}

/* Returns 1 if any projection/navigation overlay window exists, 0 if none,
 * -1 on out-of-domain response (fail closed). Never closes overlays. */
static inline int avh_overlay_state(void) {
    static const uint32_t overlays[4] = {
        AVH_WIN_CARPLAY, AVH_WIN_AAP_MODE, AVH_WIN_NAVI, AVH_WIN_APPRADIO
    };
    int any = 0;
    for (unsigned i = 0; i < 4u; ++i) {
        uint32_t ex = stock_win_exists(overlays[i]);
        if (ex > 1u)
            return -1;
        if (ex == 1u)
            any = 1;
    }
    return any;
}

/* Submit a Material Home MATERIAL_SELECT_SOURCE request through Pioneer's
 * verified stock UI entry points. Must be called on task 31's stock stack
 * with no controller lock held, while Home (window 43) is top.
 *
 * Fails closed (returns AVH_SOURCE_UNAVAILABLE) whenever ineligible, and
 * never performs unsolicited overlay teardown: stock handles its own
 * transitions and busy/superseded rejections. Returning AVH_SOURCE_DISPATCHED
 * confirms only request submission, not on-device switch completion.
 * AVH_SOURCE_STAY_IN_MATERIAL: stock still opens its source screen when the
 * switch completes. keep_home() in controller.c brings Home back. */
static inline int avh_select_target(uint32_t source, int pioneer) {
    if (stock_window() != AVH_WIN_HOME)
        return AVH_SOURCE_UNAVAILABLE;

    if ((source == MATERIAL_CARPLAY || source == MATERIAL_ANDROID_AUTO) &&
        !avh_source_eligible(source))
        return AVH_SOURCE_UNAVAILABLE;
    if (source == MATERIAL_CARPLAY) {
        stock_win_open(AVH_WIN_CARPLAY, AVH_WIN_EMPTY, 0u, 0u);
        return AVH_SOURCE_DISPATCHED;
    }
    if (source == MATERIAL_ANDROID_AUTO) {
        stock_aap_show(0u);
        return AVH_SOURCE_DISPATCHED;
    }

    uint32_t target_sys = 0u;
    uint32_t req_code = 0u;
    switch (source) {
    case MATERIAL_BLUETOOTH:
        target_sys = AVH_SYS_BTAUDIO;
        req_code = AVH_REQ_BTAUDIO;
        break;
    case MATERIAL_RADIO:
        target_sys = AVH_SYS_RADIO;
        req_code = AVH_REQ_RADIO;
        break;
    case MATERIAL_USB:
        target_sys = AVH_SYS_USB;
        req_code = AVH_REQ_USB;
        break;
    case MATERIAL_AUX:
        target_sys = AVH_SYS_AUX;
        req_code = AVH_REQ_AUX;
        break;
    default:
        return AVH_SOURCE_UNAVAILABLE;
    }

    /* The current source can disappear from the selectable mask. Staying
     * on it needs no switch request, but still honors every interrupt. */
    if (stock_front_source() == target_sys) {
        if (avh_source_interrupt_blocked(target_sys))
            return AVH_SOURCE_UNAVAILABLE;
        if (!pioneer)
            return AVH_SOURCE_STAY_IN_MATERIAL;
    } else if (!avh_source_eligible(source)) {
        return AVH_SOURCE_UNAVAILABLE;
    }
    if (!pioneer) {
        stock_select_source(req_code, 0u);
        return AVH_SOURCE_STAY_IN_MATERIAL;
    }

    int win_st = avh_source_window_state(source);
    int ov_st = avh_overlay_state();
    if (win_st < 0 || ov_st < 0)
        return AVH_SOURCE_UNAVAILABLE;

    /* Dismiss Home directly only when the exact AV source is already active,
     * its stock window is open, and no projection/navigation overlay is open.
     * Otherwise delegate to stock_select_source() and let stock mediate any
     * overlay teardown or busy rejection. */
    if (stock_front_source() == target_sys && win_st == 1 && ov_st == 0) {
        stock_win_close(AVH_WIN_HOME, 0u);
        return AVH_SOURCE_DISPATCHED;
    }

    stock_select_source(req_code, 0u);
    return AVH_SOURCE_DISPATCHED;
}

static inline int avh_source_select(uint32_t source) {
    return avh_select_target(source, 0);
}

static inline int avh_source_open_pioneer(uint32_t source) {
    return avh_select_target(source, 1);
}

/* Native actions already passed Home and interrupt checks in dispatch. */
static inline uint32_t avh_disc_open(void) {
    uint32_t cur;
    uint8_t avail[4], alt[4];
    if (!avh_source_initialized(&cur, avail, alt) || !(avail[0] & 1)) return 0;
    stock_select_source(AVH_REQ_DISC, 0);
    return AVH_SOURCE_DISPATCHED;
}

/* Composite AV. Pioneer selects it with request 9 at 0x203d2ab4 and shows
 * its picture in window 3, which AUX uses too (0x205e3938). Material has no
 * video surface, so the picture opens only from its own button. */
static inline uint32_t avh_av_open(int video) {
    int live = stock_front_source() == AVH_SYS_AV;
    if (video) {
        uint32_t window = stock_win_exists(AVH_WIN_AUX);
        int overlay = avh_overlay_state();
        if (!live || window > 1u || overlay < 0) return 0;
        if (window && !overlay) {
            stock_win_close(AVH_WIN_HOME, 0);
            return AVH_SOURCE_DISPATCHED;
        }
    } else {
        uint32_t cur;
        uint8_t avail[4], alt[4];
        if (live || !avh_source_initialized(&cur, avail, alt) ||
            !avh_source_configured(AVH_SYS_AV) || !((avail[1] >> 5) & 1u)) return 0;
    }
    stock_select_source(AVH_REQ_AV, 0);
    return AVH_SOURCE_DISPATCHED;
}

/* A drive can retain its form and text after eject or power-off. */
static inline int avh_disc_active(uint32_t form, uint32_t state) {
    return form && form <= 18 && state < 19 && state != 8 && state != 9;
}

/* A USB front can persist while the drive is unplugged. Recheck the
 * same media type and state domains as playback at command dispatch. */
static inline uint32_t avh_usb_state(uint32_t type) {
    if (!type || type > 3 || stock_usb_device_type() > AVH_USB_DEV_MAX) return 0;
    uint32_t state = stock_usb_play_state(type);
    return state <= 21 ? state : 0;
}

static inline int avh_disc_folders(uint32_t form) {
    return (form >= 3 && form <= 6) || form == 13;
}

/* Audio CDs (2, 14) have tracks only. While loading (2, 10) or in
 * the disc menu (13) the old item's labels can still be present. */
static inline int avh_disc_transition(uint32_t state) {
    return !state || state == 2 || state == 10 || state == 13;
}

static inline int avh_disc_browsable(int folders_only) {
    uint32_t form = stock_disc_form(), state = stock_disc_state();
    if (!avh_disc_active(form, state) || avh_disc_transition(state))
        return 0;
    return avh_disc_folders(form) || (!folders_only && (form == 2 || form == 14));
}

/* Never retarget a delayed media action to another stock input. USB and
 * Disc share a Material source, but use different command dispatchers. */
static inline int avh_media_route_live(uint32_t front) {
    if (stock_front_source() != front) return 0;
    if (front == AVH_SYS_USB || front == AVH_SYS_DISC) {
        if (stock_ext_mode() != 0) return 0;
        if (front == AVH_SYS_USB && !avh_usb_state(stock_usb_media_type())) return 0;
        if (front == AVH_SYS_DISC) {
            uint32_t form = stock_disc_form(), state = stock_disc_state();
            if (!avh_disc_active(form, state) || avh_disc_transition(state)) return 0;
        }
    }
    return stock_window() == AVH_WIN_HOME && !avh_source_interrupt_blocked(front) &&
           stock_front_source() == front;
}

static inline uint32_t avh_folder_step(int32_t step, uint32_t front) {
    if ((step != 1 && step != -1) ||
        (front == AVH_SYS_DISC && !avh_disc_browsable(1)) || !avh_media_route_live(front)) return 0;
    switch (front) {
    case AVH_SYS_USB: return stock_usb_cmd(step > 0 ? 10 : 11, 0);
    case AVH_SYS_DISC: return stock_disc_cmd(step > 0 ? 8 : 9, 0);
    default: return 0;
    }
}


/* Radio has a separate station and preset-bank check in avh_radio_transport. */
static inline int avh_source_transport(uint32_t source, uint32_t cmd, uint32_t arg,
                                       uint32_t front) {
    uint32_t op;
    int bt = source == MATERIAL_BLUETOOTH && front == AVH_SYS_BTAUDIO;
    /* Disc shares the existing Material USB media player ABI. */
    int disc = source == MATERIAL_USB && front == AVH_SYS_DISC;
    int usb = source == MATERIAL_USB && front == AVH_SYS_USB;
    if (!usb && !disc && !(bt && stock_bt_connected() == 1)) return 0;
    switch (cmd) {
    case MATERIAL_NEXT: op = 0; break;
    case MATERIAL_PREVIOUS: op = 1; break;
    case MATERIAL_PLAY: op = disc ? 3 : 2; break;
    case MATERIAL_PAUSE: op = bt ? 4 : disc ? 2 : 3; break;
    case MATERIAL_REPEAT:
    case MATERIAL_SHUFFLE:
        if (arg > 1) return 0;
        if (bt)
            op = (cmd == MATERIAL_REPEAT ? 11u : 14u) - arg;
        else
            op = cmd == MATERIAL_REPEAT ? 5 : disc ? 6 : 9;
        break;
    default: return 0;
    }
    if (!avh_media_route_live(front)) return 0;
    if (bt) return stock_btaudio_cmd(op) == 1;
    return (disc ? stock_disc_cmd(op, 0) : stock_usb_cmd(op, 0)) == 1;
}

/* Copy bounded printable ASCII from src into dst, stripping trailing spaces.
 * Rejects control bytes and non-ASCII bytes by clearing dst (fail closed). */
static inline void avh_copy_ascii(uint8_t *dst, size_t dst_cap, const uint8_t *src,
                                  size_t src_cap) {
    if (!dst || dst_cap == 0 || !src)
        return;
    size_t out = 0;
    for (size_t i = 0; i < src_cap && src[i] != 0; ++i) {
        uint8_t c = src[i];
        if (c < 0x20u || c > 0x7eu) {
            dst[0] = 0;
            return;
        }
        if (out + 1u < dst_cap)
            dst[out++] = c;
    }
    while (out > 0 && dst[out - 1u] == (uint8_t)' ')
        --out;
    dst[out] = 0;
}

/* Validate and copy bounded UTF-8 without C0/C1 control characters into dst.
 * Clears dst on malformed UTF-8 or any control code point (fail closed). */
static inline void avh_copy_utf8(uint8_t *dst, size_t dst_cap, const uint8_t *src,
                                 size_t src_cap) {
    if (!dst || dst_cap == 0 || !src)
        return;
    size_t i = 0;
    size_t out = 0;
    while (i < src_cap && src[i] != 0) {
        uint8_t b0 = src[i];
        size_t need = 1u;
        uint32_t cp = 0u;
        if (b0 < 0x80u) {
            cp = b0;
        } else if (b0 >= 0xc2u && b0 <= 0xdfu) {
            need = 2u;
            if (i + 1u >= src_cap || (src[i + 1u] & 0xc0u) != 0x80u) {
                dst[0] = 0;
                return;
            }
            cp = ((uint32_t)(b0 & 0x1fu) << 6) | (uint32_t)(src[i + 1u] & 0x3fu);
        } else if (b0 >= 0xe0u && b0 <= 0xefu) {
            need = 3u;
            if (i + 2u >= src_cap || (src[i + 1u] & 0xc0u) != 0x80u ||
                (src[i + 2u] & 0xc0u) != 0x80u) {
                dst[0] = 0;
                return;
            }
            uint8_t b1 = src[i + 1u];
            if ((b0 == 0xe0u && b1 < 0xa0u) || (b0 == 0xedu && b1 >= 0xa0u)) {
                dst[0] = 0;
                return;
            }
            cp = ((uint32_t)(b0 & 0x0fu) << 12) | ((uint32_t)(b1 & 0x3fu) << 6) |
                 (uint32_t)(src[i + 2u] & 0x3fu);
        } else if (b0 >= 0xf0u && b0 <= 0xf4u) {
            need = 4u;
            if (i + 3u >= src_cap || (src[i + 1u] & 0xc0u) != 0x80u ||
                (src[i + 2u] & 0xc0u) != 0x80u || (src[i + 3u] & 0xc0u) != 0x80u) {
                dst[0] = 0;
                return;
            }
            uint8_t b1 = src[i + 1u];
            if ((b0 == 0xf0u && b1 < 0x90u) || (b0 == 0xf4u && b1 > 0x8fu)) {
                dst[0] = 0;
                return;
            }
            cp = ((uint32_t)(b0 & 0x07u) << 18) | ((uint32_t)(b1 & 0x3fu) << 12) |
                 ((uint32_t)(src[i + 2u] & 0x3fu) << 6) | (uint32_t)(src[i + 3u] & 0x3fu);
        } else {
            dst[0] = 0;
            return;
        }
        if (cp < 0x20u || (cp >= 0x7fu && cp <= 0x9fu)) {
            dst[0] = 0;
            return;
        }
        if (out + need >= dst_cap)
            break;
        for (size_t k = 0; k < need; ++k)
            dst[out++] = src[i + k];
        i += need;
    }
    dst[out] = 0;
}

/* Records can be unaligned. A BOM takes precedence over the first
 * ASCII-range unit, with native little endian as the fallback. */
static inline uint32_t avh_utf16_unit(const uint8_t *s, int be) {
    return ((uint32_t)s[!be] << 8) | s[be];
}

static inline void avh_copy_utf16(uint8_t *dst, size_t cap, const uint8_t *s, size_t bytes) {
    size_t i = 0, out = 0;
    uint32_t first = avh_utf16_unit(s, 0);
    int be = first == 0xfffe;
    if (be || first == 0xfeff)
        i = 2;
    else {
        for (size_t j = 0; j + 1 < bytes && (s[j] || s[j + 1]); j += 2) {
            if (!s[j] || !s[j + 1]) {
                be = !s[j];
                break;
            }
        }
    }
    while (i + 1 < bytes) {
        uint32_t c = avh_utf16_unit(s + i, be);
        i += 2;
        if (!c) break;
        if (c >= 0xd800 && c <= 0xdbff && i + 1 < bytes) {
            uint32_t low = avh_utf16_unit(s + i, be);
            if (low >= 0xdc00 && low <= 0xdfff) {
                c = 0x10000 + ((c - 0xd800) << 10) + low - 0xdc00;
                i += 2;
            }
        }
        if ((c >= 0xd800 && c <= 0xdfff) || c < 32 || (c >= 0x7f && c <= 0x9f))
            c = 0xfffd;
        unsigned len = c < 0x80 ? 1 : c < 0x800 ? 2 : c < 0x10000 ? 3 : 4;
        if (out + len >= cap) break;
        for (unsigned k = len - 1; k; --k) {
            dst[out + k] = 0x80 | (c & 63);
            c >>= 6;
        }
        dst[out] = (uint8_t)(c | (len == 1 ? 0 : len == 2 ? 0xc0 : len == 3 ? 0xe0 : 0xf0));
        out += len;
    }
    dst[out] = 0;
}

static inline void avh_decode_text(uint8_t *dst, size_t cap, uint8_t charset,
                                   const uint8_t *text, size_t bytes) {
    if (charset == 9u || charset == 10u)
        avh_copy_utf8(dst, cap, text, bytes);
    else if (charset == 8u)
        avh_copy_utf16(dst, cap, text, bytes);
    else if (charset >= 1u && charset <= 7u)
        avh_copy_ascii(dst, cap, text, bytes);
}

static inline void avh_copy_bt_record(uint8_t dst[96], const uint8_t *rec) {
    if (rec && rec[0] == 2u)
        avh_decode_text(dst, 96, rec[1], rec + 2, 66);
}

static inline void avh_copy_media_text(uint8_t *dst, size_t cap, const struct stock_text *rec) {
    if (rec && rec->state == 2)
        avh_decode_text(dst, cap, rec->charset, rec->text, sizeof rec->text);
}

enum avh_disc_row {
    AVH_DISC_ALBUM = 0, AVH_DISC_ARTIST = 1, AVH_DISC_TITLE = 2,
    AVH_DISC_FILENAME = 3, AVH_DISC_FOLDER = 4
};

static inline void avh_media_telemetry(struct avh_telemetry *t) {
    t->disc_avail = t->avail_mask[0] & 1;
    t->disc_form = stock_disc_form();
    t->disc_state = stock_disc_state();
    if (t->front_source == AVH_SYS_USB) {
        uint32_t type = stock_usb_media_type();
        if (!avh_usb_state(type)) return;
        t->media_repeat = stock_usb_repeat(type);
        t->media_shuffle = stock_usb_shuffle(type);
        avh_copy_media_text(t->media_folder, sizeof t->media_folder, stock_usb_folder());
    } else if (t->front_source == AVH_SYS_DISC && avh_disc_active(t->disc_form, t->disc_state) &&
               !avh_disc_transition(t->disc_state)) {
        t->media_repeat = stock_disc_repeat();
        t->media_shuffle = stock_disc_shuffle();
        uint32_t row = avh_disc_folders(t->disc_form) ? AVH_DISC_FOLDER : AVH_DISC_ALBUM;
        avh_copy_media_text(t->media_folder, sizeof t->media_folder,
                            stock_disc_text(t->disc_form, row));
    }
}

static inline uint32_t avh_parse_radio_khz(const uint8_t digits[6], uint8_t dot_pos, int is_fm) {
    if (is_fm && (dot_pos < 1u || dot_pos > 5u))
        return 0u;
    if (!is_fm && dot_pos != 0u)
        return 0u;
    uint32_t whole = 0u;
    uint32_t frac = 0u;
    unsigned whole_n = 0u;
    unsigned frac_n = 0u;
    for (unsigned i = 0; i < 6u; ++i) {
        uint8_t d = digits[i];
        if (d == 0x0fu)
            continue;
        if (d > 9u)
            return 0u;
        if (is_fm && i >= dot_pos) {
            if (frac_n >= 3u)
                return 0u;
            frac = frac * 10u + d;
            ++frac_n;
        } else {
            whole = whole * 10u + d;
            ++whole_n;
        }
    }
    if (whole_n == 0u)
        return 0u;
    if (!is_fm)
        return (whole >= 100u && whole <= 30000u) ? whole : 0u;
    if (frac_n == 0u)
        return 0u;
    if (frac_n == 1u)
        frac *= 100u;
    else if (frac_n == 2u)
        frac *= 10u;
    uint32_t khz = whole * 1000u + frac;
    return (khz >= 60000u && khz <= 110000u) ? khz : 0u;
}

/* The stock preset reader writes aligned words. Its 0x16b4-byte workspace
 * is needed only while sampling radio. The stock renderer at 0x20544df0
 * reads six digits at +8 and the decimal point at +0x14 in each row. */
__attribute__((noinline))
static int avh_radio_presets(struct material_now *out, int fm, uint32_t sub) {
    uint32_t words[0x16b4 / sizeof(uint32_t)];
    uint8_t *buf = (uint8_t *)words;
    buf[0x70] = 0;
    stock_radio_presets(buf);
    if (buf[0x70] != 2) return 0;
    /* 0x203e539c derives the bank from the first visible row. The copy at
     * 0x203e53fc can stop early. Never treat a partial, unaligned or old
     * bank as six empty slots on the newly selected subband. */
    if (!sub || sub > (fm ? 3u : 2u) || buf[0x19] != sub || words[1] != 6u * sub - 5u ||
        words[0] > words[1] || words[2] < words[1] + 5u) return 0;
    for (unsigned i = 0; i < 6; ++i) {
        const uint8_t *row = buf + 0x284 + 0x110 * i;
        if (row[0] == 0) continue;
        if (row[0] != 1 && row[0] != 3) return 0;
        out->presets[i] = avh_parse_radio_khz(row + 8, row[0x14], fm);
        if (!out->presets[i]) return 0;
    }
    return 1;
}

/* 0x203bf820 and 0x203bf84c update distinct fields. PTY can take
 * ownership of the tuner while the ordinary operation still reads idle. */
static inline uint32_t avh_radio_pty_mode(void) {
    const volatile uint8_t *bank = stock_bt_control_bank();
    return bank ? bank[0x268] : UINT32_MAX;
}

static inline uint32_t avh_radio_raw_operation(void) {
    const volatile uint8_t *bank = stock_bt_control_bank();
    return bank ? bank[0x25f] : UINT32_MAX;
}

/* A submitted PTY request can precede the new mode in the status bank.
 * Keep the old transport unavailable until the next report or timeout. */
static struct { uint32_t ticket, ms; } radio_pty_wait;

static inline uint32_t avh_radio_operation(void) {
    uint32_t mode = avh_radio_pty_mode();
    if (mode == 145 || mode == 9 || mode == UINT32_MAX || radio_pty_wait.ticket)
        return UINT32_MAX;
    return avh_radio_raw_operation();
}

static inline int avh_radio_route_live(void) {
    return stock_ext_mode() == 0 && avh_media_route_live(AVH_SYS_RADIO);
}

static inline uint32_t avh_radio_frequency(int fm) {
    uint8_t digits[6] = {0}, dot = 0, flag = 0;
    stock_radio_freq(digits, &dot, &flag);
    return avh_parse_radio_khz(digits, dot, fm);
}

/* 0x20542030 indexes the station PTY table at 0xa00950b0. The four
 * PTY search groups use a different getter. Codes 0 and 32 are blank. */
static inline void avh_radio_program_type(struct material_now *out, uint32_t code) {
    static const char labels[32][16] = {
        "", "News", "Affairs", "Information", "Sport", "Education", "Drama", "Culture",
        "Science", "Varied", "Pop music", "Rock music", "Easy music", "Light classics",
        "Classical", "Other music", "Weather", "Finance", "Children", "Social", "Religion",
        "Phone in", "Travel", "Leisure", "Jazz", "Country", "National music", "Oldies",
        "Folk music", "Documentary", "Test", "Alarm"
    };
    if (code && code < 32 && !out->artist[0])
        avh_copy_ascii(out->artist, sizeof out->artist, (const uint8_t *)labels[code],
                       sizeof labels[code]);
}

/* The caller supplies a zeroed report with source and session filled in.
 * Bracket the stock list copy with station reads. Never combine an old
 * frequency and bank with the controls for a newly selected station. */
static inline void avh_radio_snapshot(struct material_now *out) {
    if (stock_front_source() != AVH_SYS_RADIO || !avh_source_eligible(MATERIAL_RADIO))
        return;
    uint32_t type = stock_radio_band_type(), sub = stock_radio_subband();
    int fm = type == 1;
    if (!type || type > 4 || (fm && (!sub || sub > 3))) return;
    uint32_t operation = avh_radio_operation();
    uint32_t hash = avh_fnv1a_u32(2166136261u, MATERIAL_RADIO);
    hash = avh_fnv1a_u32(hash, type);
    hash = avh_fnv1a_u32(hash, sub);
    if (operation == 2) {
        /* 0x205431e8 opens the BSM cancellation dialog for operation 2.
         * Its target is this band, independent of each frequency scanned. */
        if (stock_radio_band_type() != type || stock_radio_subband() != sub ||
            avh_radio_operation() != 2 || !avh_radio_route_live()) return;
        out->state = MATERIAL_READY;
        out->band = fm ? sub - 1 : 3;
        out->caps = MATERIAL_CAN_CANCEL_BEST_STATIONS;
        hash = avh_fnv1a_u32(hash, out->caps);
        out->item = hash ? hash : 1u;
        return;
    }
    uint32_t khz = avh_radio_frequency(fm);
    if (!khz) return;
    uint8_t ps[8] = {0};
    stock_radio_ps(ps);
    uint32_t pty = fm && operation == 0 ? stock_radio_pty() : 0;
    int ready = type <= 2 && avh_radio_presets(out, fm, sub);
    if (!ready) avh_zero_bytes((uint8_t *)out->presets, sizeof out->presets);
    if (stock_radio_band_type() != type || stock_radio_subband() != sub ||
        avh_radio_frequency(fm) != khz || avh_radio_operation() != operation ||
        stock_front_source() != AVH_SYS_RADIO || avh_source_interrupt_blocked(AVH_SYS_RADIO)) {
        avh_zero_bytes((uint8_t *)out->presets, sizeof out->presets);
        return;
    }
    avh_copy_ascii(out->title, sizeof out->title, ps, sizeof ps);
    if (pty && pty == stock_radio_pty()) avh_radio_program_type(out, pty);
    out->band = fm ? sub - 1 : 3;
    out->khz = khz;
    out->state = MATERIAL_PLAYING;
    if (operation == 0 && stock_ext_mode() == 0) {
        out->caps = MATERIAL_CAN_STEP | MATERIAL_CAN_SCAN | MATERIAL_CAN_BAND;
        if (ready) out->caps |= MATERIAL_CAN_RECALL | MATERIAL_CAN_STORE_PRESET |
                                MATERIAL_CAN_BEST_STATIONS;
    }
    hash = avh_fnv1a_u32(hash, khz);
    hash = avh_fnv1a_u32(hash, out->caps);
    for (unsigned i = 0; i < 6; ++i)
        hash = avh_fnv1a_u32(hash, out->presets[i]);
    hash = avh_fnv1a_text(hash, out->title, sizeof out->title);
    out->item = hash ? hash : 1u;
}

/* 8.11 0x2053d1ec and 0x2053d27c use the source-2 tables at
 * 0x20cd7830 (tap) and 0x20cd7870 (two-second hold). */
__attribute__((noinline))
static int avh_radio_transport(uint32_t cmd, uint32_t arg, uint32_t front, uint32_t item) {
    if (!item || front != AVH_SYS_RADIO || !avh_radio_route_live()) return 0;
    struct material_now live;
    avh_zero_bytes((uint8_t *)&live, sizeof live);
    avh_radio_snapshot(&live);
    if (live.item != item || !live.caps) return 0;
    /* BSM cancel at 0x2053d340 is the sole command allowed while scanning. */
    if (live.caps == MATERIAL_CAN_CANCEL_BEST_STATIONS)
        return cmd == MATERIAL_CANCEL_BEST_STATIONS && !arg && avh_radio_route_live() &&
               avh_radio_operation() == 2 && stock_radio_cmd(6, 0) == 1;
    uint32_t op;
    switch (cmd) {
    case MATERIAL_STEP_DOWN: op = 1; break;
    case MATERIAL_STEP_UP: op = 0; break;
    case MATERIAL_SCAN_DOWN: op = 3; break;
    case MATERIAL_SCAN_UP: op = 2; break;
    case MATERIAL_BAND:
        if (arg != ((live.band + 1) & 3u)) return 0;
        op = arg == 3 ? 10 : 9;
        break;
    case MATERIAL_RECALL:
        if (arg >= 6 || !(live.caps & MATERIAL_CAN_RECALL) || !live.presets[arg]) return 0;
        op = 12 + arg;
        break;
    case MATERIAL_STORE_PRESET:
        if (arg >= 6 || !(live.caps & MATERIAL_CAN_STORE_PRESET)) return 0;
        op = 18 + arg;
        break;
    case MATERIAL_BEST_STATIONS:
        if (arg || !(live.caps & MATERIAL_CAN_BEST_STATIONS)) return 0;
        op = 5; /* BSM button, 0x20541a48. */
        break;
    default: return 0;
    }
    if (cmd < MATERIAL_BAND && arg) return 0;
    return avh_radio_route_live() && avh_radio_operation() == 0 && stock_radio_cmd(op, 1) == 1;
}

/* Stock USB time fields are pointers to unpacked decimal digits, with
 * 0xf padding. They are not aligned integers. */
static inline int32_t avh_usb_seconds(const uint8_t *min, const uint8_t *sec) {
    if (!min || !sec) return 0;
    unsigned m = 0, s = 0;
    for (unsigned i = 0; i < 6; ++i) {
        unsigned digit = i < 4 ? min[i] : sec[i - 4];
        if (digit == 15) continue;
        if (digit > 9) return 0;
        if (i < 4) m = m * 10 + digit;
        else s = s * 10 + digit;
    }
    return s < 60 ? (int32_t)(60 * m + s) : 0;
}

static inline uint32_t avh_time_ms(int32_t seconds) {
    return (uint32_t)seconds <= UINT32_MAX / 1000u ? (uint32_t)seconds * 1000u : 0;
}

static inline void avh_times(struct material_now *out, int32_t elapsed, int32_t total) {
    out->duration_ms = avh_time_ms(total);
    out->position_ms = avh_time_ms(elapsed);
    if (out->duration_ms && out->position_ms > out->duration_ms)
        out->position_ms = out->duration_ms;
}

/* Pioneer's artwork producer at 0x20369880 compares the USB folder
 * and file numbers in the common status bank. In its alternate mode
 * (+0x2d2 nonzero), only the file number participates. Two files can
 * have identical title, artist and duration and still need new artwork. */
static inline uint32_t avh_usb_file(void) {
    const volatile uint8_t *bank = stock_bt_control_bank();
    if (!bank) return 0;
    uint32_t folder = bank[0x2d2] ? 0 : bank[0x2ac] | (bank[0x2ad] << 8);
    return (folder << 16) | bank[0x2ae] | (bank[0x2af] << 8);
}

static inline int avh_source_playback(uint32_t session, uint32_t source,
                                      struct material_now_with_album *report) {
    if (!report || session == 0u || source < MATERIAL_BLUETOOTH || source > MATERIAL_AUX)
        return 0;
    avh_zero_bytes((uint8_t *)report, sizeof *report);
    struct material_now *out = &report->now;
    out->session = session;
    out->source = source;
    out->state = MATERIAL_UNAVAILABLE;

    uint32_t cur = stock_front_source();
    if (avh_source_interrupt_blocked(cur))
        return 1;
    uint32_t hash = 2166136261u;
    hash = avh_fnv1a_u32(hash, source);

    if (source == MATERIAL_RADIO) {
        avh_radio_snapshot(out);
        return 1;
    }

    if (source == MATERIAL_BLUETOOTH) {
        if (cur != AVH_SYS_BTAUDIO || stock_bt_connected() != 1u)
            return 1;
        uint32_t st = stock_bt_play_state();
        if (st == 0u || st > 3u)
            return 1;
        if (st == 3u)
            out->state = MATERIAL_PLAYING;
        else if (st == 2u)
            out->state = MATERIAL_PAUSED;
        else
            out->state = MATERIAL_READY;
        avh_copy_bt_record(out->title, stock_bt_title());
        avh_copy_bt_record(out->artist, stock_bt_artist());
        /* Stock BT screen copies the album record at 0x20481184. It can
         * arrive later than title and artist, independently of browsing. */
        avh_copy_bt_record(report->album, stock_bt_album());
        avh_times(out, stock_bt_elapsed(), stock_bt_total());
        out->caps = MATERIAL_CAN_PLAY | MATERIAL_CAN_SKIP | MATERIAL_CAN_REPEAT | MATERIAL_CAN_SHUFFLE;
        /* Stock toggle handlers 0x2058a0e4 and 0x2058a170. */
        if (stock_bt_repeat() == 7) out->modes |= MATERIAL_CAN_REPEAT;
        if (stock_bt_shuffle() == 1) out->modes |= MATERIAL_CAN_SHUFFLE;
        hash = avh_fnv1a_text(hash, out->title, sizeof out->title);
        hash = avh_fnv1a_text(hash, out->artist, sizeof out->artist);
        out->item = hash ? hash : 1u;
        return 1;
    }

    if (source == MATERIAL_USB && cur == AVH_SYS_DISC) {
        uint32_t form = stock_disc_form(), st = stock_disc_state();
        if (!avh_disc_active(form, st) || avh_disc_transition(st)) return 1;
        /* Stock play/pause handlers 0x204931f4 and 0x20595be4 send Pause
         * in states 3, 6 and 13, Resume in the other states. */
        out->state = st == 3 || st == 6 ? MATERIAL_PLAYING :
                     st == 7 ? MATERIAL_PAUSED : MATERIAL_READY;
        avh_copy_media_text(out->title, sizeof out->title, stock_disc_text(form, AVH_DISC_TITLE));
        if (!out->title[0])
            avh_copy_media_text(out->title, sizeof out->title, stock_disc_text(form, AVH_DISC_FILENAME));
        avh_copy_media_text(out->artist, sizeof out->artist, stock_disc_text(form, AVH_DISC_ARTIST));
        if (!out->artist[0])
            avh_copy_media_text(out->artist, sizeof out->artist, stock_disc_text(form, AVH_DISC_ALBUM));
        out->caps = MATERIAL_CAN_PLAY | MATERIAL_CAN_SKIP | MATERIAL_CAN_REPEAT | MATERIAL_CAN_SHUFFLE;
        uint32_t repeat = stock_disc_repeat();
        if (repeat >= 2 && repeat <= 6) out->modes |= MATERIAL_CAN_REPEAT;
        if (stock_disc_shuffle() == 2) out->modes |= MATERIAL_CAN_SHUFFLE;
        hash = avh_fnv1a_u32(hash, cur);
        hash = avh_fnv1a_u32(hash, form);
        hash = avh_fnv1a_text(hash, out->title, sizeof out->title);
        hash = avh_fnv1a_text(hash, out->artist, sizeof out->artist);
        out->item = hash ? hash : 1u;
        return 1;
    }

    if (source == MATERIAL_USB) {
        if (cur != AVH_SYS_USB)
            return 1;
        uint32_t mtype = stock_usb_media_type();
        uint32_t st = avh_usb_state(mtype);
        if (!st)
            return 1;
        if (st == 3u)
            out->state = MATERIAL_PAUSED;
        else if (st == 4u || st == 5u || st == 6u || st == 7u || st == 13u || st == 14u ||
                 st == 17u)
            out->state = MATERIAL_PLAYING;
        else
            out->state = MATERIAL_READY;
        avh_times(out, avh_usb_seconds(stock_usb_elapsed_min(mtype), stock_usb_elapsed_sec(mtype)),
                  avh_usb_seconds(stock_usb_total_min(mtype), stock_usb_total_sec(mtype)));
        avh_copy_media_text(out->title, sizeof out->title, stock_usb_title());
        if (!out->title[0])
            avh_copy_media_text(out->title, sizeof out->title, stock_usb_filename());
        avh_copy_media_text(out->artist, sizeof out->artist, stock_usb_artist());
        if (!out->artist[0])
            avh_copy_media_text(out->artist, sizeof out->artist, stock_usb_album());
        out->caps = MATERIAL_CAN_PLAY | MATERIAL_CAN_SKIP | MATERIAL_CAN_REPEAT | MATERIAL_CAN_SHUFFLE;
        uint32_t repeat = stock_usb_repeat(mtype);
        if (repeat == 3 || repeat == 4) out->modes |= MATERIAL_CAN_REPEAT;
        if (stock_usb_shuffle(mtype) == 2) out->modes |= MATERIAL_CAN_SHUFFLE;
        hash = avh_fnv1a_text(hash, out->title, sizeof out->title);
        hash = avh_fnv1a_text(hash, out->artist, sizeof out->artist);
        hash = avh_fnv1a_u32(hash, mtype);
        hash = avh_fnv1a_u32(hash, out->duration_ms);
        if (mtype == 1) hash = avh_fnv1a_u32(hash, avh_usb_file());
        out->item = hash ? hash : 1u;
        return 1;
    }

    if (source == MATERIAL_AUX) {
        if (cur != AVH_SYS_AUX)
            return 1;
        out->state = MATERIAL_READY;
        out->item = 1u;
        return 1;
    }

    return 1;
}

/* Read verified wired USB CarPlay / Android Auto connection state for
 * material_projection(configured, allowed, active, step). Fails closed to all
 * zeros on uninitialized, out-of-domain, ambiguous dual, or contradictory
 * external-mode states, and clears allowed=0 while call/speech/priority/IDL
 * guards are active. */
static inline void avh_source_projection(uint8_t *configured, uint8_t *allowed, uint8_t *active,
                                         uint8_t *step) {
    if (!configured || !allowed || !active || !step)
        return;
    *configured = 0u;
    *allowed = 0u;
    *active = 0u;
    *step = 0u;

    uint32_t cur = 0u;
    uint8_t avail[4];
    uint8_t alt[4];
    int cp = 0;
    int aa = 0;
    if (!avh_source_initialized(&cur, avail, alt) || !avh_projection_state(&cp, &aa))
        return;

    int clear = !avh_source_interrupt_blocked(cur);
    if (cp && !aa) {
        *configured = 1u;
        *allowed = clear ? 1u : 0u;
        *active = 1u;
        *step = 3u;
    } else if (aa && !cp) {
        uint32_t aap_ok = stock_aap_allowed();
        if (aap_ok > 1u)
            return;
        *configured = 2u;
        *allowed = (clear && aap_ok == 1u) ? 2u : 0u;
        *active = 2u;
        *step = 3u;
    }
}

#ifdef __cplusplus
}
#endif

#endif
