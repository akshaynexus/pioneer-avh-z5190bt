/* Native source-selection and read-only playback feedback binding for the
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

#ifdef __cplusplus
extern "C" {
#endif

_Static_assert(sizeof(uintptr_t) == 4 && sizeof(struct material_now) == 256, "ARM32 ABI mismatch");

enum avh_source_result {
    AVH_SOURCE_UNAVAILABLE = 0,
    /* Stock UI request submitted; does not confirm on-device transition. */
    AVH_SOURCE_DISPATCHED = 1
};

enum avh_stock_ids {
    AVH_WIN_AAP_MODE = 0,
    AVH_WIN_AUX = 3,
    AVH_WIN_APPRADIO = 4,
    AVH_WIN_NAVI = 5,
    AVH_WIN_BTAUDIO = 6,
    AVH_WIN_SYS_PRIORITY = 16,
    AVH_WIN_CAMERA = 17,
    AVH_WIN_CARPLAY = 20,
    AVH_WIN_POWER_OFF = 32,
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
    AVH_SYS_TEL_INTERRUPT = 7,
    AVH_SYS_AUX = 14,
    AVH_SYS_USB = 16,
    AVH_SYS_BTAUDIO = 22,
    AVH_SYS_MAX = 34,

    AVH_REQ_RADIO = 5,
    AVH_REQ_AUX = 10,
    AVH_REQ_USB = 11,
    AVH_REQ_BTAUDIO = 15,

    AVH_EXT_APPRADIO = 2,
    AVH_EXT_CARPLAY = 3,
    AVH_EXT_AAP = 4,
    AVH_EXT_MAX = 4,

    AVH_USB_DEV_AAP = 3,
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
extern uint32_t stock_bt_connected(void);
extern uint32_t stock_bt_play_state(void);
extern const uint8_t *stock_bt_title(void);
extern const uint8_t *stock_bt_artist(void);
extern uint32_t stock_usb_media_type(void);
extern uint32_t stock_usb_play_state(uint32_t media_type);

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
    static const uint32_t priority_wins[8] = {
        AVH_WIN_SYS_PRIORITY, AVH_WIN_CAMERA,     AVH_WIN_POWER_OFF,
        AVH_WIN_FLAP,         AVH_WIN_ALERT,      AVH_WIN_PROHIBITION,
        AVH_WIN_PROHIBITION_SUB, AVH_WIN_PROHIBITION_WARN
    };
    for (unsigned i = 0; i < 8u; ++i) {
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
 * uninitialized (e.g. carplay_active == 3), out-of-domain, dual-active, or
 * stale contradictory external-mode states (fail closed). */
static inline int avh_projection_state(int *cp_out, int *aa_out) {
    *cp_out = 0;
    *aa_out = 0;
    uint32_t cp = stock_carplay_active();
    uint32_t aa = stock_aap_connected();
    uint32_t ext = stock_ext_mode();
    if (cp > 1u || aa > 1u || ext > AVH_EXT_MAX)
        return 0;
    if (cp == 1u && aa == 1u)
        return 0;
    if (ext == AVH_EXT_CARPLAY && cp == 0u)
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
    if (!avh_projection_state(&cp, &aa))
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
               !(udev == AVH_USB_DEV_AAP && aa) &&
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
 * confirms only request submission, not on-device switch completion. */
static inline int avh_source_select(uint32_t source) {
    if (stock_window() != AVH_WIN_HOME || !avh_source_eligible(source))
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

static inline void avh_copy_bt_record(uint8_t dst[96], const uint8_t *rec) {
    if (!rec || rec[0] != 2u)
        return;
    uint8_t charset = rec[1];
    if (charset == 9u || charset == 10u)
        avh_copy_utf8(dst, 96u, rec + 2, 66u);
    else if (charset >= 1u && charset <= 7u)
        avh_copy_ascii(dst, 96u, rec + 2, 66u);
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

/* Populate a schema-valid, read-only material_now snapshot for playback feedback
 * (caps = 0; transport commands remain unbound). Returns 1 if out is valid to
 * pass to material_playback(), or 0 if session/source/out is invalid. */
static inline int avh_source_playback(uint32_t session, uint32_t source,
                                      struct material_now *out) {
    if (!out || session == 0u || source < MATERIAL_BLUETOOTH || source > MATERIAL_AUX)
        return 0;
    avh_zero_bytes((uint8_t *)out, sizeof *out);
    out->session = session;
    out->source = source;
    out->state = MATERIAL_UNAVAILABLE;

    if (!avh_source_eligible(source))
        return 1;

    uint32_t cur = stock_front_source();
    uint32_t hash = 2166136261u;
    hash = avh_fnv1a_u32(hash, source);

    if (source == MATERIAL_RADIO) {
        if (cur != AVH_SYS_RADIO)
            return 1;
        uint32_t btype = stock_radio_band_type();
        uint32_t band = 0u;
        int is_fm = 0;
        if (btype == 1u) {
            uint32_t sub = stock_radio_subband();
            if (sub < 1u || sub > 3u)
                return 1;
            band = sub - 1u;
            is_fm = 1;
        } else if (btype >= 2u && btype <= 4u) {
            band = 3u;
        } else {
            return 1;
        }
        uint8_t digits[6];
        uint8_t dot = 0u;
        uint8_t flag = 0u;
        avh_zero_bytes(digits, sizeof digits);
        stock_radio_freq(digits, &dot, &flag);
        uint32_t khz = avh_parse_radio_khz(digits, dot, is_fm);
        if (khz == 0u)
            return 1;
        uint8_t ps[8];
        avh_zero_bytes(ps, sizeof ps);
        stock_radio_ps(ps);
        avh_copy_ascii(out->title, sizeof out->title, ps, sizeof ps);
        out->band = band;
        out->khz = khz;
        out->state = MATERIAL_PLAYING;
        hash = avh_fnv1a_u32(hash, band);
        hash = avh_fnv1a_u32(hash, khz);
        hash = avh_fnv1a_text(hash, out->title, sizeof out->title);
        out->item = hash ? hash : 1u;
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
        hash = avh_fnv1a_text(hash, out->title, sizeof out->title);
        hash = avh_fnv1a_text(hash, out->artist, sizeof out->artist);
        out->item = hash ? hash : 1u;
        return 1;
    }

    if (source == MATERIAL_USB) {
        if (cur != AVH_SYS_USB)
            return 1;
        uint32_t mtype = stock_usb_media_type();
        if (mtype == 0u || mtype > 3u)
            return 1;
        uint32_t st = stock_usb_play_state(mtype);
        if (st == 0u || st > 21u)
            return 1;
        if (st == 3u)
            out->state = MATERIAL_PAUSED;
        else if (st == 4u || st == 5u || st == 6u || st == 7u || st == 13u || st == 14u ||
                 st == 17u)
            out->state = MATERIAL_PLAYING;
        else
            out->state = MATERIAL_READY;
        hash = avh_fnv1a_u32(hash, mtype);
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
