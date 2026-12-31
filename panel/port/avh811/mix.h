/* CVJ2791-G 8.11 MIXTRAX and physical key illumination. The two settings
 * pages use different domains, but share the packet 41 value service. */
#ifndef AVH811_MIX_H
#define AVH811_MIX_H

extern uint32_t stock_mix_time(uint32_t field);
extern uint32_t stock_mix_profile(uint32_t key);
extern uint32_t stock_mix_duration_set(uint32_t duration);
extern uint32_t stock_mix_display(void);
extern void stock_mix_display_set(uint32_t on);
extern uint32_t stock_mix_display_saved(void);
extern void stock_mix_settings_set(uint32_t field, uint32_t value);
extern uint32_t stock_mix_flag(uint32_t index);
extern uint32_t stock_mix_flag_set(uint32_t index, uint32_t flag);
extern uint32_t stock_mix_transition_set(uint32_t index, uint32_t flag);
extern void stock_mix_profile_set(uint32_t key, uint32_t value);
extern uint32_t stock_mix_style(void);
extern uint32_t stock_mix_style_set(uint32_t style);
extern void stock_mix_custom(void);
extern uint32_t stock_mix_flash(void);
extern uint32_t stock_system_value(uint32_t cmd, uint32_t len, const uint8_t *data, uint32_t arg);
extern uint32_t stock_key_mode(void);
extern uint32_t stock_key_tone(void);
extern uint32_t stock_key_level(void);
extern uint32_t stock_key_notify(uint32_t cmd, uint32_t arg);
extern const uint8_t *stock_mix_status(void);

static int mix_usb(uint32_t front) {
    if (front != AVH_SYS_USB || stock_usb_media_type() != 1) return 0;
    uint32_t s = avh_usb_state(1);
    return (s >= 3 && s <= 7) || s == 13 || s == 14 || s == 17;
}

/* The Home route produces one Memo action on release. Task 31 tracks
 * the whole contact independently, including changes which reverse while
 * ordinary telemetry is paused. Detail 27 is catalog::detail_code("keys"). */
enum { KEY_LIGHTING_DETAIL = 27, KEY_MEMO_HOLD_MS = 2000 };
static struct {
    uint32_t stamp, since;
} key_memo;
static void check_key_memo(int down);

/* Normal telemetry pauses during contacts. Retain any lost permission,
 * including a disappearing USB audio session while the front stays USB. */
static void check_input_permission(int down) {
    if (down || key_memo.stamp) check_key_memo(down);
    if (down) {
        state.input_contact = 0;
        state.mix_contact = 0;
        state.disc_contact = 0;
        if (state.page != MATERIAL_PAGE_SETTINGS &&
            !(state.page == MATERIAL_PAGE_PLAYER && state.source == MATERIAL_USB)) return;
        uint32_t front = stock_front_source();
        state.input_contact = front >= AVH_SYS_MIN && front <= AVH_SYS_MAX ? front : UINT8_MAX;
        state.mix_contact = front == AVH_SYS_USB;
        if (front == AVH_SYS_DISC) state.disc_contact = stock_disc_form();
    }
    uint32_t front = state.input_contact;
    if (!front || front == UINT8_MAX) return;
    if (!autoeq_idle() || !input_granted(front)) state.input_contact = UINT8_MAX;
    if (state.mix_contact && !mix_usb(front)) state.mix_contact = 0;
    if (state.disc_contact && (stock_disc_form() != state.disc_contact ||
        !avh_media_route_live(AVH_SYS_DISC))) state.disc_contact = 0;
}

static int mix_status_valid(const uint8_t *bank) {
    /* 0x20399fb4 selects one of the two STSMNG banks. */
    return (uintptr_t)bank == 0xa0415164u || (uintptr_t)bank == 0xa0415164u + 0x21c78;
}

static int mix_packet_ready(const uint8_t *bank) {
    /* Packet 22/6 includes mode, duration and both effect masks even when
     * the user changes just one field. Never resend missing or stale data. */
    for (uint32_t i = 0x1c474; i <= 0x1c480; ++i)
        if (bank[i] != 1 && bank[i] != 2) return 0;
    return stock_mix_time(2) + 1 == bank[0x1c479] &&
           stock_mix_flag(5) == bank[0x1c47a];
}

static int mix_profile_ready(void) {
    /* 0x20389ab8 copies these two profile bytes into packet 22/6. Only
     * the masks assembled by 0x20388df4 and 0x20388d4c are supported. */
    return input_profile_ready() && !(stock_mix_profile(0x322) & ~0xf9u) &&
           !(stock_mix_profile(0x323) & ~0x3fu);
}

static int key_mode_valid(uint32_t mode) {
    return (mode >= 1 && mode <= 5) || mode == 12 || mode == 13;
}

struct mix_values {
    uint8_t duration, display, cut, style, flash;
    uint8_t mode, tone, level, needs_cut;
    uint16_t effects;
};

/* OEM window 49, in screen order. Its six audition buttons are separate
 * from these ten checkboxes. Preserve the unlisted first-mask bit 3 and
 * cut-in bit 0, even when the four visible crossfade effects are all off. */
static const uint8_t mix_bit[] = {7, 5, 6, 4, 10, 11, 8, 9, 12, 13};
static const uint8_t mix_index[] = {0, 2, 1, 3, 2, 3, 0, 1, 4, 5};
enum { MIX_FLAGS = 0x3ff9, MIX_SAVE = 11, MIX_CHANGED = 0x4000, MIX_WAIT = 0x8000 };

static uint16_t mix_effects(const uint8_t *bank, uint32_t style) {
    /* 0x20388df4 and 0x20388d4c in one status bank. Bits 1/2 cannot
     * occur in packet 22/6. Use them to qualify feedback with its style. */
    static const uint8_t positions[] = {7, 6, 5, 4, 3, 0, 0, 12, 13, 10, 11, 8, 9};
    uint16_t result = (uint16_t)(style << 1);
    for (uint32_t i = 0; i < sizeof positions; ++i)
        if (i != 5 && bank[0x1c474 + i] == 2) result |= 1u << positions[i];
    /* A saved style changes before its masks arrive. Only a checkbox
     * request can authorize saving, and only for its exact MCU echo. */
    if (style == 3 && result == state.mix_edited &&
        ((result & 0xf9) != stock_mix_profile(0x322) ||
         (result >> 8) != stock_mix_profile(0x323))) result |= MIX_CHANGED;
    return result;
}

static void mix_read(struct mix_values *r, uint32_t front) {
    const uint8_t *bank = stock_mix_status();
    if (!input_model() || !mix_status_valid(bank)) return;
    uint32_t mode = stock_key_mode() + 1, tone = stock_key_tone(), level = stock_key_level();
    /* Each getter resolves the bank separately. Ignore a bank flip
     * between those reads instead of combining two snapshots. */
    if (stock_mix_status() != bank) return;
    if (key_mode_valid(mode) && tone <= 111 && level >= 1 && level <= 20) {
        r->mode = mode;
        r->tone = tone + 1;
        r->level = level;
    }
    if (!mix_usb(front)) return;
    uint32_t display = stock_mix_display(), flash = stock_mix_flash();
    if (display <= 1 && (stock_mix_display_saved() >> 4) == display) r->display = display + 1;
    if (flash <= 15) r->flash = flash + 1;
    uint32_t duration = stock_mix_time(1);
    if (duration > 6 || !mix_packet_ready(bank) || stock_mix_status() != bank) return;
    r->duration = duration + 1;
    r->cut = bank[0x1c47a];
    if (mix_profile_ready()) {
        uint32_t style = stock_mix_style();
        if (style <= 1 || style == 3) {
            r->style = style == 3 ? 3 : style + 1;
            r->effects = mix_effects(bank, r->style);
            r->needs_cut = r->cut != 2 && (stock_mix_profile(0x322) & 1);
            if (stock_mix_status() != bank) {
                r->style = 0;
                r->effects = 0;
            }
        }
    }
}

/* A second change before the MCU echoes packet 22/6 would restore the
 * previous mask. Only a fresh status sample can release this interlock. */
static int mix_waiting(void) {
    return state.mix_pending && stock_tick() - state.mix_sent < 1500u;
}

static void mix_telemetry(struct avh_telemetry *t) {
    struct mix_values r = {0};
    mix_read(&r, t->front_source);
    t->mix_duration = r.duration;
    t->mix_display = r.display;
    t->mix_cut = r.cut;
    t->mix_style = r.style;
    t->mix_effects = r.effects;
    t->mix_needs_cut = r.needs_cut;
    if (mix_waiting() && (r.effects & ~MIX_CHANGED) != state.mix_pending) {
        if (r.effects) t->mix_effects |= MIX_WAIT;
    } else {
        if (state.mix_edited != (r.effects & ~MIX_CHANGED)) state.mix_edited = 0;
        state.mix_pending = 0;
    }
    t->mix_flash = r.flash;
    t->key_mode = r.mode;
    t->key_tone = r.tone;
    t->key_level = r.level;
}

static uint32_t key_memo_stamp(const struct mix_values *r) {
    if (r->mode != 12 || !r->tone || !r->level) return 0;
    return r->mode | ((uint32_t)r->tone << 8) | ((uint32_t)r->level << 16);
}

static void check_key_memo(int down) {
    if (state.page != MATERIAL_PAGE_SETTINGS || state.detail != KEY_LIGHTING_DETAIL) {
        key_memo.stamp = 0;
        return;
    }
    struct mix_values r = {0};
    mix_read(&r, 0); /* Read just the keys, independently of USB playback. */
    uint32_t stamp = key_memo_stamp(&r);
    if (down) {
        key_memo.since = stock_tick();
        key_memo.stamp = stamp;
    } else if (stamp != key_memo.stamp) {
        key_memo.stamp = 0;
    }
}

static int mix_matches(uint32_t op, uint32_t front, uint32_t target, uint32_t expected) {
    struct mix_values r = {0};
    mix_read(&r, front);
    switch (op) {
    case AVH_ACT_MIX_DURATION: return target <= 7 && r.duration == expected;
    case AVH_ACT_MIX_DISPLAY: return target <= 2 && r.display == expected;
    case AVH_ACT_MIX_CUT: return target <= 2 && r.cut == expected;
    case AVH_ACT_MIX_STYLE: return target <= 3 && r.style == expected &&
                                   !(target == 3 && r.needs_cut);
    case AVH_ACT_MIX_FLASH: return target <= 16 && r.flash == expected;
    case AVH_ACT_MIX_EFFECT:
        return r.effects && r.effects == expected &&
               (target <= 10 || (target == MIX_SAVE && (r.effects & MIX_CHANGED)));
    case AVH_ACT_KEY_MEMO:
        return target <= 2 && key_memo.stamp == expected && key_memo_stamp(&r) == expected;
    case AVH_ACT_KEY_MODE: return key_mode_valid(target) && r.mode == expected;
    case AVH_ACT_KEY_TONE: return r.mode == 12 && target <= 112 && r.tone == expected;
    case AVH_ACT_KEY_LEVEL: return r.mode == 12 && target <= 20 && r.level == expected;
    default: return 0;
    }
}

static uint32_t mix_change(uint32_t front, uint32_t target, uint32_t expected) {
    if (target == MIX_SAVE) {
        /* Like 0x205cf86c, save only MCU feedback in Custom mode. Do
         * this on an explicit Save, never on an unacknowledged change. */
        uint32_t a = expected & 0xf9u, b = (expected >> 8) & 0x3fu;
        if (stock_mix_profile(0x322) != a) stock_mix_profile_set(0x322, a);
        if (!input_granted(front) || !autoeq_idle() || !input_model() ||
            !mix_profile_ready() || stock_mix_profile(0x322) != a) return 0;
        if (stock_mix_profile(0x323) == b) return 1;
        if (!mix_matches(AVH_ACT_MIX_EFFECT, front, MIX_SAVE, expected)) return 0;
        stock_mix_profile_set(0x323, b);
        return stock_mix_profile(0x323) == b;
    }
    uint32_t i = target - 1, bit = 1u << mix_bit[i], flag = expected & bit ? 1 : 2;
    uint32_t sent = i < 4 ? stock_mix_flag_set(mix_index[i], flag) :
                            stock_mix_transition_set(mix_index[i], flag);
    if (!sent) return 0;
    state.mix_pending = ((expected ^ bit) & MIX_FLAGS) | (3u << 1);
    state.mix_edited = state.mix_pending;
    state.mix_sent = stock_tick();
    /* 0x205d03dc selects Custom after the per-flag packet. Style 3
     * updates the mode only. Recalling Custom here would undo the edit. */
    if (stock_mix_style() != 3 && input_granted(front) && autoeq_idle() &&
        input_model() && mix_usb(front)) stock_mix_style_set(3);
    return stock_mix_style() == 3;
}

static uint32_t mix_action(uint32_t op, uint32_t target, uint32_t expected) {
    uint32_t front = stock_front_source();
    if ((op <= AVH_ACT_MIX_FLASH || op == AVH_ACT_MIX_EFFECT) &&
        state.input_contact && !state.mix_contact) return 0;
    if ((op == AVH_ACT_MIX_DURATION || op == AVH_ACT_MIX_CUT ||
         op == AVH_ACT_MIX_STYLE || op == AVH_ACT_MIX_EFFECT) && mix_waiting()) return 0;
    if (!target || !expected || (expected == target && op != AVH_ACT_MIX_EFFECT) ||
        !mix_matches(op, front, target, expected) ||
        !input_granted(front) || !mix_matches(op, front, target, expected)) return 0;
    uint8_t raw = target - 1;
    switch (op) {
    case AVH_ACT_MIX_DURATION: return stock_mix_duration_set(raw);
    case AVH_ACT_MIX_DISPLAY:
        stock_mix_display_set(raw);
        if (!input_granted(front) || !input_model() || !mix_usb(front) ||
            stock_mix_display() != raw || (stock_mix_display_saved() >> 4) + 1 != expected) return 0;
        stock_mix_settings_set(2, raw);
        return (stock_mix_display_saved() >> 4) == raw;
    case AVH_ACT_MIX_CUT: return stock_mix_flag_set(5, target);
    case AVH_ACT_MIX_EFFECT: return mix_change(front, target, expected);
    case AVH_ACT_MIX_STYLE: {
        /* USB masks from 0x2038a510/54c and 0x20389ae4. Unlike the
         * status bank, the style byte in the profile changes immediately. */
        uint32_t masks = target == 1 ? 0x3ff0u : target == 2 ? 0x21e0u :
                         stock_mix_profile(0x322) | (stock_mix_profile(0x323) << 8);
        /* Custom can set a stored Cut-in bit but cannot clear it.
         * Never let its packet disagree with the persisted cut toggle. */
        if (stock_mix_flag(5) == 2) masks |= 1;
        else if (masks & 1) return 0;
        if (target == 3) stock_mix_custom();
        else if (!stock_mix_style_set(raw)) return 0;
        state.mix_edited = 0;
        state.mix_pending = masks | (target << 1);
        state.mix_sent = stock_tick();
        return stock_mix_style() == (target == 3 ? 3u : raw);
    }
    case AVH_ACT_MIX_FLASH: return stock_system_value(10, 1, &raw, 0);
    case AVH_ACT_KEY_MODE:
        /* The seven shared entries at 0x20cd9ca8 and 0x20cd9d34 map raw
         * modes to packet 40 commands. Fixed colors also send packet 59. */
        if (!stock_cam_cmd(116 + raw, 0)) return 0;
        if (target > 5) return 1;
        return input_granted(front) && input_model() && stock_key_notify(0, 0);
    case AVH_ACT_KEY_MEMO:
        /* Custom control 121 uses 130 on short release (0x20559300)
         * and 131 after 2 seconds (0x20559680). Neither requires a
         * guessed profile value or the fixed-color notification. */
        if (!state.input_contact || load(&state.pressed) ||
            state.page != MATERIAL_PAGE_SETTINGS || state.detail != KEY_LIGHTING_DETAIL ||
            (target == 2 && stock_tick() - key_memo.since < KEY_MEMO_HOLD_MS)) return 0;
        key_memo.stamp = 0;
        return stock_cam_cmd(target == 2 ? 131 : 130, 0);
    case AVH_ACT_KEY_TONE: return stock_system_value(7, 1, &raw, 0);
    case AVH_ACT_KEY_LEVEL:
        raw = target;
        return stock_system_value(12, 1, &raw, 0);
    default: return 0;
    }
}
#endif
