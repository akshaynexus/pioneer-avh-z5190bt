/* CVJ2791-G 8.11, Task 31 only. See docs/NATIVE-PAIRING.md. */
#ifndef AVH811_DIAL_H
#define AVH811_DIAL_H

extern int stock_bt_dial(const uint8_t *number);

enum { AVH_CALL_DETAIL = 31 }; /* avh_state::catalog::detail_code("calls") */

static int dial_page(void) {
    return state.page == MATERIAL_PAGE_SETTINGS && state.detail == AVH_CALL_DETAIL;
}

/* 0x20475194 checks 0x2040683c before direct dialing. 0x2036cbec
 * takes the device number from 0x2036b600 (+0x4dc), independently
 * of the audio connection. Never change the selected phone here. */
static uint32_t dial_route(void) {
    uint32_t slot = state.bt_hands_free;
    if (!state.bt_generation || !slot || slot > 5 || !(state.bt_occupied & (1u << (slot - 1))) ||
        stock_bt_hfp_state() != 1 || stock_bt_hfp_slot() != slot || stock_bt_other_hfp() ||
        pairing_status() != AVH_PIN_READY || stock_window() != HOME_ID ||
        stock_carplay_interrupt() || stock_aap_interrupt() || avh_vol_osd_flags()) return 0;
    const uint8_t *bank = stock_bt_control_bank();
    if (!bank || bank[0x485] != 1 || bank[0x4dc] != slot || bank[1270]) return 0;
    return (stock_front_source() << 16) | ((uint32_t)state.bt_generation << 8) | slot;
}

static uint32_t dial_token(void) {
    return state.dial_route ?
        (state.dial_epoch << 16) | (state.dial_route & 0xffffu) : 0;
}

static void read_dial(struct avh_telemetry *t) {
    uint32_t route = 0;
    if (t->bt_generation && t->bt_hfp_state == 1 && t->bt_pin_ready == AVH_PIN_READY &&
        t->bt_hfp_slot == state.bt_hands_free && !t->proj_audio_focus) {
        route = dial_route();
        if (route >> 16 != t->front_source) route = 0;
    }
    if (route != state.dial_route) {
        state.dial_route = route;
        if (++state.dial_epoch > 0x7fffu) state.dial_epoch = 1;
    }
    if (route) t->bt_call_token = dial_token();
}

static void erase_dial(uint8_t *number) {
    volatile uint8_t *out = number;
    for (unsigned i = 0; i < 33; ++i) out[i] = 0;
}

static void perform_dial(struct native_action *a, uint32_t root, uint32_t focus) {
    uint32_t route = state.dial_route, token = dial_token();
    state.dial_route = 0; /* Never replay a submission, including on rejection. */
    unsigned n = 0;
    while (n < 32 && a->number[n] >= '0' && a->number[n] <= '9') ++n;
    int valid = n >= 2;
    for (; n < 33; ++n) valid &= a->number[n] == 0;
    if (valid && token && (uint32_t)a->a == token && dial_page() &&
        read_bt_devices(0) && grant_live(root) && load(&state.focus) == focus &&
        owner() == root && !load(&state.call_gap) && dial_route() == route) {
        /* Stock synchronously copies the digits, including to its redial
         * buffer. Return 1 means submitted, never an established call. */
        (void)stock_bt_dial(a->number);
    }
    erase_dial(a->number);
}
#endif
