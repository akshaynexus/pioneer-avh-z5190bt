/* CVJ2791-G. Mirror the active DVD setup and slideshow controls. Only
 * Pioneer's own services change playback. See docs/NATIVE-VIDEO.md. */
#ifndef AVH811_VIDEO_H
#define AVH811_VIDEO_H

extern uint32_t stock_dvd_aspect(void);
extern uint32_t stock_dvd_angle(void);
extern uint32_t stock_dvd_auto(void);
extern uint32_t stock_dvd_subtitle(void);
extern uint32_t stock_dvd_audio(void);
extern uint32_t stock_dvd_menu(void);
extern uint32_t stock_photo_interval(void);
extern uint32_t stock_video_blocked(void);
extern uint32_t stock_aux_video_state(void);
extern uint32_t stock_fit_route(void);
extern uint32_t stock_fit_get(void);
extern void stock_fit_set(uint32_t value);

/* Window 34 handles video and photos separately. Its mode numbers are
 * not the indices in Material's portable catalog. Do not route a camera,
 * a projection overlay or the generic no-picture profile through here. */
enum { FIT_VIDEO = 1, FIT_PHOTO = 2, FIT_DETAIL = 26 };
static int fit_valid(uint32_t group, uint32_t value) {
    if (group == FIT_VIDEO) return value >= 1 && value <= 3;
    return group == FIT_PHOTO && (value == 1 || value == 7);
}

static int video_disc_matches(uint32_t form);
static uint32_t fit_read(uint32_t front) {
    if (front != AVH_SYS_DISC && front != AVH_SYS_USB && front != 13 && front != AVH_SYS_AUX)
        return 0;
    if (!input_model() || !input_profile_ready() || front != stock_front_source() ||
        stock_ext_mode() != 0 || stock_video_blocked()) return 0;
    const uint8_t *bank = stock_mix_status();
    if (!mix_status_valid(bank)) return 0;
    uint32_t group = FIT_VIDEO, route, profile, form = 0;
    if (front == AVH_SYS_DISC) {
        form = stock_disc_form();
        if (form > 18 || !(0x78e80u & (1u << form)) || !video_disc_matches(form)) return 0;
        route = 0;
        profile = 0x263;
    } else if (front == AVH_SYS_USB) {
        form = bank[3];
        uint32_t type = stock_usb_media_type(), play = avh_usb_state(type);
        group = type == 3 ? FIT_PHOTO : FIT_VIDEO;
        if ((type != 2 && type != 3) ||
            (group == FIT_PHOTO ? form != 8 : !(form == 7 || (form >= 15 && form <= 20))) ||
            !avh_media_route_live(front) ||
            !((play >= 3 && play <= 7) || play == 13 || play == 14 || play == 17))
            return 0;
        route = 1;
        profile = group == FIT_PHOTO ? 0x265 : 0x264;
    } else {
        /* 2046bcf4 refreshes a window-owned cache. Use its pure AUX getter
         * and the fixed AV result directly, without writing that cache. */
        if ((uint8_t)word(0xa0519a90) != front) return 0;
        if (front == 13 ? stock_av_setting() != 2 :
            stock_aux_setting() != 2 || stock_aux_video_state() != 2) return 0;
        route = front == 13 ? 4 : 5;
        profile = 0x263 + route;
    }
    /* The stock getter and setter both resolve the active route internally.
     * Require the live value and its matching saved slot to agree. */
    if (stock_fit_route() != route) return 0;
    uint32_t mode = stock_fit_get();
    if (!fit_valid(group, mode) || stock_mix_profile(profile) != mode ||
        stock_front_source() != front || stock_fit_route() != route ||
        stock_mix_status() != bank || (front == AVH_SYS_USB && form != bank[3])) return 0;
    return mode | group << 8 | form << 16 | front << 24;
}

/* Normal polling pauses while touching the screen. Latch even transient
 * profile, format, signal or permission loss while the finger is down. */
static uint32_t fit_contact;
static void check_fit_contact(int down) {
    if (down) {
        fit_contact = 0;
        if (state.page != MATERIAL_PAGE_SETTINGS || state.detail != FIT_DETAIL) return;
    } else if (!fit_contact) return;
    uint32_t front = state.input_contact;
    uint32_t current = front && input_granted(front) && autoeq_idle() ? fit_read(front) : 0;
    if (down) fit_contact = current;
    else if (current != fit_contact) fit_contact = 0;
}

static uint32_t fit_action(uint32_t target, uint32_t stamp) {
    uint32_t saved = fit_contact, front = stamp >> 24;
    fit_contact = 0;
    if (!saved || saved != stamp || (stamp & 255) == target ||
        !fit_valid((stamp >> 8) & 255, target) || state.page != MATERIAL_PAGE_SETTINGS ||
        load(&state.pressed) || !input_granted(front) || !autoeq_idle() ||
        fit_read(front) != stamp || !input_granted(front)) return 0;
    stock_fit_set(target);
    return fit_read(front) == ((stamp & ~255u) | target);
}

static int dvd_letter(uint32_t b) {
    return b >= 1 && b <= 0x26 && (b & 15) < 10;
}

static int video_valid(uint32_t op, uint32_t value) {
    if (!value) return 0;
    switch (op) {
    case AVH_ACT_DVD_ASPECT: return value <= 3;
    case AVH_ACT_DVD_ANGLE:
    case AVH_ACT_DVD_AUTO: return value <= 2;
    case AVH_ACT_PHOTO_INTERVAL: return value <= 4;
    case AVH_ACT_DVD_SUBTITLE:
    case AVH_ACT_DVD_AUDIO:
    case AVH_ACT_DVD_MENU: return dvd_letter(value >> 8) && dvd_letter(value & 255);
    default: return 0;
    }
}

static uint32_t video_read(uint32_t op) {
    uint32_t value;
    switch (op) {
    case AVH_ACT_DVD_ASPECT: value = stock_dvd_aspect(); break;
    case AVH_ACT_DVD_ANGLE: value = stock_dvd_angle(); break;
    case AVH_ACT_DVD_AUTO: value = stock_dvd_auto(); break;
    case AVH_ACT_DVD_SUBTITLE: value = stock_dvd_subtitle(); break;
    case AVH_ACT_DVD_AUDIO: value = stock_dvd_audio(); break;
    case AVH_ACT_DVD_MENU: value = stock_dvd_menu(); break;
    case AVH_ACT_PHOTO_INTERVAL: value = stock_photo_interval(); break;
    default: return 0;
    }
    return video_valid(op, value) ? value : 0;
}

static void video_telemetry(struct avh_telemetry *t) {
    const uint8_t *bank = stock_mix_status();
    if (!input_model() || !mix_status_valid(bank)) return;
    t->photo_interval = video_read(AVH_ACT_PHOTO_INTERVAL);
    t->screen_fit = fit_read(t->front_source);
    if (t->front_source == AVH_SYS_DISC && t->disc_avail &&
        avh_disc_active(t->disc_form, t->disc_state) && !avh_disc_transition(t->disc_state)) {
        t->dvd_aspect = video_read(AVH_ACT_DVD_ASPECT);
        t->dvd_angle = video_read(AVH_ACT_DVD_ANGLE);
        t->dvd_auto = video_read(AVH_ACT_DVD_AUTO);
        for (unsigned i = 0; i < 3; ++i)
            t->dvd_lang[i] = video_read(AVH_ACT_DVD_SUBTITLE + i);
    }
    if (stock_mix_status() != bank) {
        avh_zero_bytes((uint8_t *)t->dvd_lang, sizeof t->dvd_lang);
        t->dvd_aspect = t->dvd_angle = t->dvd_auto = t->photo_interval = 0;
        t->screen_fit = 0;
    }
}

static int video_disc_matches(uint32_t form) {
    _Alignas(4) uint8_t alt[4], mask[4];
    return form && stock_source_masks(mask, alt) == 2 && (mask[0] & 1) &&
           stock_disc_form() == form && avh_media_route_live(AVH_SYS_DISC);
}

static uint32_t video_action(uint32_t op, uint32_t target, uint32_t stamp) {
    uint32_t front = (stamp >> 16) & 255, form = stamp >> 24, old = stamp & 65535;
    const uint8_t *bank = stock_mix_status();
    if (!video_valid(op, target) || !video_valid(op, old) || target == old ||
        !mix_status_valid(bank) || !input_model() || !input_granted(front) ||
        video_read(op) != old || !autoeq_idle()) return 0;
    if (op == AVH_ACT_PHOTO_INTERVAL) {
        if (form) return 0;
    } else if (front != AVH_SYS_DISC || !video_disc_matches(form) ||
               (state.input_contact && state.disc_contact != form)) return 0;
    if (video_read(op) != old || stock_mix_status() != bank || !input_granted(front)) return 0;
    switch (op) {
    case AVH_ACT_DVD_ASPECT: return stock_cam_cmd(103 + target, 0);
    case AVH_ACT_DVD_ANGLE: return stock_cam_cmd(target == 2 ? 95 : 96, 0);
    case AVH_ACT_DVD_AUTO: return stock_cam_cmd(target == 2 ? 101 : 102, 0);
    case AVH_ACT_PHOTO_INTERVAL: {
        /* 0x20502920 encodes seconds as BCD and Manual as FF. */
        static const uint8_t seconds[] = {0x05, 0x10, 0x15, 0xff};
        return stock_system_value(6, 1, &seconds[target - 1], 0);
    }
    case AVH_ACT_DVD_SUBTITLE:
    case AVH_ACT_DVD_AUDIO:
    case AVH_ACT_DVD_MENU: {
        const uint8_t code[2] = {target >> 8, target & 255};
        return stock_system_value(op - AVH_ACT_DVD_SUBTITLE + 1, 2, code, 0);
    }
    default: return 0;
    }
}
#endif
