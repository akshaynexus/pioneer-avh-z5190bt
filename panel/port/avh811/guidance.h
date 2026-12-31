/* AVH-Z5190BT 8.11 phone mixer. See docs/NATIVE-GUIDANCE.md.
 * Task 31 owns the sample and the outstanding command. No master fallback. */
#ifndef AVH811_GUIDANCE_H
#define AVH811_GUIDANCE_H

extern uint32_t stock_guidance_volume(void);
extern uint32_t stock_guidance_mute(void);
extern uint32_t stock_app_mix_kind(void);
extern uint32_t stock_mix_channel(void);
extern uint32_t stock_app_radio_sound(void);
static int input_model(void);
static int autoeq_idle(void);
static int grant_live(uint32_t root);

/* avh_state::catalog::detail_code("guidance") on the native bridge. */
enum { GUIDE_DETAIL = 36, GUIDE_REFRESH_MS = 125, GUIDE_TIMEOUT_MS = 1500 };

/* 0x20529d54 only shows AppRadio on supported front sources. Its second
 * kind also requires receiver output (key 61). 0x20528ff4 must select
 * channel 2 or a stock volume step could affect main audio instead. */
static uint32_t guidance_route(void) {
    uint32_t cp = stock_carplay_active(), aa = stock_aap_connected();
    uint32_t app = cp == 0 && aa == 0 ? stock_app_mix_kind() : 0;
    if (cp != 1 && aa != 1 && !app) return 0;
    uint32_t front = stock_front_source();
    if (front < AVH_SYS_MIN || front > AVH_SYS_MAX || (front >= 3 && front <= 5) ||
        front == AVH_SYS_TEL_INTERRUPT || front == 30 || stock_ext_mode() ||
        stock_cam_mode() || phone_busy() || !autoeq_idle() || avh_vol_osd_flags() ||
        avh_source_interrupt_blocked(front)) return 0;
    if (cp == 1 && aa == 0) return (front << 24) | (AVH_EXT_CARPLAY << 16);
    if ((cp == 0 || cp == 3) && aa == 1 && stock_aap_allowed() == 1 &&
        stock_aap_video_focus() <= 1) return (front << 24) | (AVH_EXT_AAP << 16);
    /* Keep the two kinds distinct so changing phones cancels a hold. */
    if ((app == 1 || (app == 2 && input_model() && stock_app_radio_sound() == 0)) &&
        stock_mix_channel() == 2) return (front << 24) | ((4u + app) << 16);
    return 0;
}

static uint32_t guidance_sample(void) {
    uint32_t route = guidance_route();
    if (!route || !stock_bt_control_bank()) return 0; /* Missing bank also reads level 0. */
    uint32_t level = stock_guidance_volume(), mute = stock_guidance_mute();
    if (level > 31 || (mute != 1 && mute != 2) || route != guidance_route() ||
        !stock_bt_control_bank() || level != stock_guidance_volume() ||
        mute != stock_guidance_mute()) return 0;
    return route | (mute << 8) | level;
}

/* Invalidate a gesture even if the route or level returns before release. */
static void check_guidance_permission(void) {
    if (state.page == MATERIAL_PAGE_SETTINGS && state.detail == GUIDE_DETAIL && state.guide_sample &&
        state.guide_sample != guidance_sample()) {
        state.guide_sample = 0;
        state.telemetry_ms = stock_tick() - TELEMETRY_POLL_MS;
    }
}

static uint32_t guidance_ticket(void) {
    return (state.guide_sample & 0xffffffu) | ((uint32_t)state.guide_revision << 24);
}

static void guidance_telemetry(struct avh_telemetry *t, uint32_t now) {
    uint32_t sample = guidance_sample();
    if (now - state.guide_since >= GUIDE_TIMEOUT_MS) state.guide_wait = 0;
    if (!sample || t->front_source != sample >> 24 || t->ext_mode ||
        (((sample >> 16) & 255u) >= 5 && (t->carplay_raw || t->aap_connected)) ||
        (t->carplay_raw == 1) != (((sample >> 16) & 255u) == AVH_EXT_CARPLAY) ||
        (t->aap_connected == 1) != (((sample >> 16) & 255u) == AVH_EXT_AAP)) {
        state.guide_sample = 0;
        return;
    }
    if (state.guide_wait) {
        /* Wait for the affected field to change. No predicted value and
         * no automatic retry. Revision zero displays the reading as busy. */
        uint32_t mask = state.guide_wait == AVH_ACT_GUIDANCE_STEP ? 255u : 0xff00u;
        if (!((sample ^ state.guide_before) & (0xffff0000u | mask))) {
            t->guidance = sample & 0xffffffu;
            state.guide_sample = 0;
            return;
        }
        state.guide_wait = 0;
    }
    if (sample != state.guide_sample) {
        state.guide_sample = sample;
        if (!++state.guide_revision) ++state.guide_revision;
    }
    t->guidance = guidance_ticket();
}

static uint32_t guidance_action(uint32_t op, int32_t arg, uint32_t ticket) {
    uint32_t sample = state.guide_sample;
    if (state.page != MATERIAL_PAGE_SETTINGS || state.detail != GUIDE_DETAIL ||
        !sample || state.guide_wait || ticket != guidance_ticket()) return 0;
    uint32_t level = sample & 255u, mute = (sample >> 8) & 255u;
    uint8_t cmd;
    if (op == AVH_ACT_GUIDANCE_STEP && arg == 1 && level < 31) cmd = 78;
    else if (op == AVH_ACT_GUIDANCE_STEP && arg == -1 && level > 0) cmd = 79;
    else if (op == AVH_ACT_GUIDANCE_MUTE && (uint32_t)arg == 3u - mute) cmd = 6;
    else return 0;
    uint32_t root = load(&state.root);
    if (sample != guidance_sample() || !grant_live(root) || owner() != root) return 0;
    state.guide_sample = 0;
    if (stock_audio_cmd(cmd, 0) != 1) return 0;
    state.guide_before = sample;
    state.guide_since = stock_tick();
    state.guide_wait = (uint8_t)op;
    return 1;
}
#endif
