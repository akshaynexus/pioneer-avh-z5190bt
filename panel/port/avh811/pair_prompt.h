/* Numeric comparison on the Material screen. CVJ2791-G 8.11, Task 31 only.
 * See docs/NATIVE-PAIRING.md. */
#ifndef AVH811_PAIR_PROMPT_H
#define AVH811_PAIR_PROMPT_H

extern uint32_t stock_pair_prompt(void);
extern uint32_t stock_pair_result(uint32_t phase);
extern const uint8_t *stock_bt_pair_digits(void);
extern uint32_t stock_bt_pair_accept(void);

enum {
    AVH_PAIR_NONE = 0, AVH_PAIR_CONFIRM = 1, AVH_PAIR_WORKING = 2,
    AVH_PAIR_DONE = 3, AVH_PAIR_FAILED = 4,
    AVH_PAIR_ACCEPT = 1, AVH_PAIR_DECLINE = 2,
    PAIR_CONFIRM_MS = 60000, /* Longer than the phone's own limit. */
    PAIR_WORKING_MS = 30000,
    PAIR_RESULT_MS = 3000,
    PAIR_HANDOVER_MS = 2000, /* Home lost for this long: Pioneer asks instead. */
};

/* Six decimal digits, or AVH_PAIR_NO_CODE when Pioneer supplied none. */
static uint32_t pair_digits(void) {
    const uint8_t *digits = stock_bt_pair_digits();
    uint32_t code = 0;
    for (unsigned i = 0; i < 6; ++i) {
        if (!digits || digits[i] < '0' || digits[i] > '9') return AVH_PAIR_NO_CODE;
        code = code * 10u + (digits[i] - '0');
    }
    return code;
}

/* A new serial revokes any tap aimed at the previous screen. */
static void pair_phase(uint32_t phase, uint32_t now) {
    state.pair_phase = phase;
    state.pair_since = state.pair_shown = now;
    state.pair_code = phase == AVH_PAIR_CONFIRM ? pair_digits() : 0;
    if (++state.pair_serial > 0xffffffu) state.pair_serial = 1;
    state.pair_dirty = 1;
}

static int pair_on_screen(void) { return grant_live(owner()); }

/* Replaces the call at 0x20405fe8. */
uint32_t avh_pair_prompt(void) {
    if (!pair_on_screen()) {
        if (reserved() && state.pair_phase) pair_phase(AVH_PAIR_NONE, stock_tick());
        return stock_pair_prompt();
    }
    pair_phase(AVH_PAIR_CONFIRM, stock_tick());
    return 0;
}

/* Replaces the call at 0x20405fd4. 2 = error, 3 = in progress, 4 = paired. */
uint32_t avh_pair_result(uint32_t result) {
    if (!pair_on_screen()) {
        if (reserved() && state.pair_phase) pair_phase(AVH_PAIR_NONE, stock_tick());
        return stock_pair_result(result);
    }
    uint32_t now = stock_tick();
    if (result == 3) {
        /* Progress can be reported while the question is still open. */
        if (state.pair_phase != AVH_PAIR_CONFIRM) pair_phase(AVH_PAIR_WORKING, now);
    } else if (result == 4 || result == 2) {
        /* Report only a request shown here. Declining one is not a failure. */
        if (state.pair_phase == AVH_PAIR_CONFIRM || state.pair_phase == AVH_PAIR_WORKING)
            pair_phase(result == 4 ? AVH_PAIR_DONE : AVH_PAIR_FAILED, now);
    } else if (state.pair_phase) {
        pair_phase(AVH_PAIR_NONE, now);
    }
    return 0;
}

/* Each drain, without the lease: both stock calls may open or close windows. */
static void pair_watch(uint32_t now) {
    uint32_t phase = state.pair_phase;
    if (!phase) return;
    if (pair_on_screen()) state.pair_shown = now;
    uint32_t age = now - state.pair_since;
    if (phase == AVH_PAIR_CONFIRM) {
        if (age >= PAIR_CONFIRM_MS) {
            (void)stock_bt_cmd(34, 0);
            pair_phase(AVH_PAIR_FAILED, now);
        } else if (now - state.pair_shown >= PAIR_HANDOVER_MS && !camera_priority()) {
            pair_phase(AVH_PAIR_NONE, now);
            (void)stock_pair_prompt();
        } else if (pair_digits() != state.pair_code) {
            pair_phase(AVH_PAIR_CONFIRM, now);
        }
    } else if (age >= (phase == AVH_PAIR_WORKING ? PAIR_WORKING_MS : PAIR_RESULT_MS)) {
        pair_phase(AVH_PAIR_NONE, now);
    }
}

/* With the lease. A changed question cancels a held tap and is sent at once. */
static int pair_changed(uint32_t now) {
    if (!state.pair_dirty) return 0;
    state.pair_dirty = 0;
    state.telemetry_ms = now - TELEMETRY_POLL_MS;
    return 1;
}

static void read_pair_prompt(struct avh_telemetry *t) {
    if (!state.pair_phase) return;
    t->pair_ticket = state.pair_serial << 8 | state.pair_phase;
    t->pair_code = state.pair_code;
}

/* One answer per question, only for the code that is on the screen. */
static void perform_pair(const struct native_action *action, uint32_t root, uint32_t focus) {
    if (state.pair_phase != AVH_PAIR_CONFIRM || !action->b ||
        (uint32_t)action->b != (state.pair_serial << 8 | AVH_PAIR_CONFIRM) ||
        pair_digits() != state.pair_code || !grant_live(root) ||
        load(&state.focus) != focus || owner() != root) return;
    if (action->a == AVH_PAIR_ACCEPT) {
        (void)stock_bt_pair_accept();
        stock_cam_prepare(); /* As Pioneer does for Yes and No. */
        pair_phase(AVH_PAIR_WORKING, stock_tick());
    } else if (action->a == AVH_PAIR_DECLINE) {
        stock_cam_prepare(); /* As Pioneer does for Yes and No. */
        (void)stock_bt_cmd(34, 0);
        pair_phase(AVH_PAIR_NONE, stock_tick());
    }
}
#endif
