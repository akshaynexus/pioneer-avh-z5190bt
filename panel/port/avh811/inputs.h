/* CVJ2791-G 8.11 settings, called only on Task 31. Stock menu rows, label
 * tables and command evidence are in docs/NATIVE-INPUTS.md. */
#ifndef AVH811_INPUTS_H
#define AVH811_INPUTS_H

extern uint32_t stock_av_setting(void);
extern uint32_t stock_av_options(void);
extern uint32_t stock_beep_setting(void);
extern uint32_t stock_bt_ring(void);
extern void stock_bt_ring_toggle(void);
extern uint32_t stock_av_signal(void);
extern uint32_t stock_av_signal_saved(void);
extern void stock_av_signal_set(uint32_t format);
extern uint32_t stock_aux_signal(void);
extern uint32_t stock_aux_signal_saved(void);
extern void stock_aux_signal_set(uint32_t format);
extern uint32_t stock_app_radio_sound(void);
extern void stock_app_radio_sound_set(uint32_t output);
extern uint32_t stock_app_radio_link(void);
extern uint32_t stock_auto_mix(void);
extern uint32_t stock_auto_mix_saved(void);
extern void stock_auto_mix_set(uint32_t mode);
extern void stock_auto_mix_cache_set(uint32_t enabled);
extern uint32_t stock_demo_setting(void);
extern void stock_demo_set(uint32_t enabled);
extern void stock_demo_event(uint32_t event);
extern uint32_t stock_driver_side(void);
extern void stock_driver_side_set(uint32_t right);
extern uint32_t stock_aa_launch(void);
extern void stock_aa_launch_set(uint32_t mode);
extern uint32_t stock_mute_level(void);
extern uint32_t stock_keyboard_lang(void);
extern uint32_t stock_keyboard_lang_saved(void);
extern void stock_keyboard_lang_set(uint32_t code);

static int input_bank(uint32_t slot, uint32_t bytes) {
    uint32_t bank = word(slot);
    return bank >= 0xa0005000 && bank <= 0xa0d923a8 - bytes && !(bank & 3);
}

static int input_model(void) {
    /* Class 4, variant 2. A zero in Pioneer's configuration can mean Off
     * on a working board or a missing bank. Never conflate the two. */
    return (word(0xa05bbca0) & 0xffffu) == 0x0204u && input_bank(0xa0403758, 250);
}

static int input_profile_ready(void) {
    /* Pioneer's bank 2 reader at 0x202e4540 dereferences a pointer, but
     * its writer at 0x203b0f2c always uses the fixed mirror. */
    return stock_dimmer_persist_ok() == 1 && word(0xa01923f0) == 0xa0cbf2b0u;
}

static uint32_t input_read(uint32_t op) {
    uint32_t v;
    switch (op) {
    case AVH_ACT_AV_INPUT:
        v = stock_av_setting();
        /* 3 (second camera) and 4 (Source) are display-only. */
        if (v == 3 || v == 4) return v;
        if (stock_av_options() != 2) return 0;
        break;
    case AVH_ACT_BEEP:
        v = stock_beep_setting();
        break;
    case AVH_ACT_BT_RING:
        /* 0x202e44f0 dereferences profile bank 0 unconditionally. The
         * stock getter also maps an uninitialized profile to Off. */
        if (stock_dimmer_persist_ok() != 1 || !input_bank(0xa01923e8, 0x2ce) ||
            stock_bt_ready() != 1) return 0;
        v = stock_bt_ring();
        break;
    case AVH_ACT_AV_SIGNAL:
        v = stock_av_signal();
        return v >= 1 && v <= 6 && stock_av_signal_saved() == v ? v : 0;
    case AVH_ACT_AUX_SIGNAL:
        v = stock_aux_signal();
        return v >= 1 && v <= 6 && stock_aux_signal_saved() == v ? v : 0;
    case AVH_ACT_APP_RADIO:
        if (stock_app_radio_link() != 0) return 0;
        v = stock_app_radio_sound();
        return v <= 1 ? v + 1 : 0;
    case AVH_ACT_AUTO_MIX:
        /* 0x20426d48 initializes the live flag from the saved 1/2 value.
         * The stock setter requires both the profile and the backup bank. */
        if (!input_profile_ready() || !input_bank(0xa0403754, 8)) return 0;
        v = stock_auto_mix_saved();
        if (stock_auto_mix() + 1 != v) return 0;
        break;
    case AVH_ACT_DEMO:
        v = stock_demo_setting();
        return v <= 1 ? v + 1 : 0;
    case AVH_ACT_DRIVER_SIDE:
        /* Model table entries used at 0x20512388 and 0x2051240c. */
        if (!input_profile_ready() || word(0xa008b47c) != 1 || stock_app_radio_link()) return 0;
        v = stock_driver_side();
        return v <= 1 ? v + 1 : 0;
    case AVH_ACT_AA_LAUNCH:
        if (!input_profile_ready() || word(0xa008b480) != 1 || stock_app_radio_link()) return 0;
        v = stock_aa_launch();
        break;
    case AVH_ACT_MUTE_LEVEL:
        v = stock_mute_level();
        return v >= 1 && v <= 3 ? v : 0;
    case AVH_ACT_KEYBOARD_LANG:
        if (stock_app_radio_link()) return 0;
        v = stock_keyboard_lang();
        return v < 20 && stock_keyboard_lang_saved() == v ? v + 1 : 0;
    default: return 0;
    }
    return v == 1 || v == 2 ? v : 0;
}

static void input_telemetry(struct avh_telemetry *t) {
    if (!input_model()) return;
    t->av_input = input_read(AVH_ACT_AV_INPUT);
    t->beep = input_read(AVH_ACT_BEEP);
    t->bt_ring = input_read(AVH_ACT_BT_RING);
    t->av_signal = input_read(AVH_ACT_AV_SIGNAL);
    t->aux_signal = input_read(AVH_ACT_AUX_SIGNAL);
    t->app_radio = input_read(AVH_ACT_APP_RADIO);
    t->auto_mix = input_read(AVH_ACT_AUTO_MIX);
    t->demo = input_read(AVH_ACT_DEMO);
    t->driver_side = input_read(AVH_ACT_DRIVER_SIDE);
    t->aa_launch = input_read(AVH_ACT_AA_LAUNCH);
    t->mute_level = input_read(AVH_ACT_MUTE_LEVEL);
    t->keyboard_lang = input_read(AVH_ACT_KEYBOARD_LANG);
}

static int parked_action_eligible(uint32_t front);

/* Zero indicates no settings contact. A failed check remains latched
 * until a new DOWN, including after the brake or previous source returns. */
static int input_contact_valid(uint32_t front) {
    return !state.input_contact ||
           (state.input_contact != UINT8_MAX && state.input_contact == front);
}

static int input_granted(uint32_t front) {
    const uint8_t *bt = stock_bt_control_bank();
    return front >= AVH_SYS_MIN && front <= AVH_SYS_MAX && input_contact_valid(front) &&
           bt && bt[0x480] != 3 &&
           !word(0xa0475398) && parked_action_eligible(front);
}

static uint32_t input_action(uint32_t op, uint32_t target, uint32_t expected) {
    uint32_t limit = 2;
    if (op == AVH_ACT_AV_SIGNAL || op == AVH_ACT_AUX_SIGNAL) limit = 6;
    if (op == AVH_ACT_MUTE_LEVEL) limit = 3;
    if (op == AVH_ACT_KEYBOARD_LANG) limit = 20;
    if (!target || target > limit || !expected || expected > limit || expected == target ||
        !input_model() || input_read(op) != expected) return 0;
    uint32_t front = stock_front_source();
    if (!input_granted(front) || !input_model() || input_read(op) != expected) return 0;
    switch (op) {
    case AVH_ACT_AV_INPUT:
        /* 0x204db1e8 only uses 0/1 on a two-option model. 0x20383838
         * carries general settings packet 40 as well as camera commands. */
        if (front == 13) return 0;
        return stock_cam_cmd(target - 1, 0);
    case AVH_ACT_BEEP:
        /* Both parameters matter at 0x204db848 and 0x204db858. */
        return target == 2 ? stock_cam_cmd(6, 1) : stock_cam_cmd(7, 2);
    case AVH_ACT_BT_RING:
        if (pairing_status() != AVH_PIN_READY || !input_granted(front) ||
            input_read(op) != expected) return 0;
        stock_bt_ring_toggle();
        break;
    case AVH_ACT_AV_SIGNAL:
        if (input_read(AVH_ACT_AV_INPUT) != 2) return 0;
        stock_av_signal_set(target);
        break;
    case AVH_ACT_AUX_SIGNAL:
        if (stock_aux_setting() != 2) return 0;
        stock_aux_signal_set(target);
        break;
    case AVH_ACT_APP_RADIO:
        if (stock_smartphone_mode() != 3 || stock_app_radio_link() != 0) return 0;
        stock_app_radio_sound_set(target - 1);
        break;
    case AVH_ACT_AUTO_MIX:
        stock_auto_mix_set(target);
        if (stock_auto_mix_saved() != target) return 0;
        stock_auto_mix_cache_set(target - 1);
        break;
    case AVH_ACT_DEMO:
        if (front != 1) return 0;
        stock_demo_event(target == 2 ? 22 : 23);
        if (!input_granted(front) || !input_model() || input_read(op) != expected) return 0;
        stock_demo_set(target - 1);
        break;
    case AVH_ACT_DRIVER_SIDE: {
        uint32_t mode = stock_smartphone_mode();
        if (mode != 2 && mode != 3) return 0;
        stock_driver_side_set(target - 1);
        break;
    }
    case AVH_ACT_AA_LAUNCH:
        if (stock_smartphone_mode() != 3) return 0;
        stock_aa_launch_set(target);
        break;
    case AVH_ACT_MUTE_LEVEL:
        /* 0x204dba14 sends Off=83, Mute=84 or ATT=85 through the settings
         * service. This is separate from master mute and speaker mode. */
        return stock_cam_cmd(82 + target, 0);
    case AVH_ACT_KEYBOARD_LANG:
        if (stock_smartphone_mode() != 2) return 0;
        stock_keyboard_lang_set(target - 1);
        break;
    default: return 0;
    }
    return input_model() && input_read(op) == target;
}
#endif
