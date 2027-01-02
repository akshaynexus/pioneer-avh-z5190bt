/* Direct input identification and parked changes using factory services.
 * Do not clear either assignment bank or enter the calibration timer. */
#ifndef AVH811_STEERING_H
#define AVH811_STEERING_H
extern const uint8_t *stock_wheel_table(void);
extern uint32_t stock_wheel_stage(void);
extern void stock_wheel_connection_set(uint32_t mode);
extern void stock_wheel_family_set(uint32_t family);

/* The type-4 path calls this getter at 0x20460760 just before translating
 * the raw key in place. Observe only the first sample. Preserve the exact
 * answer and all key processing, including calls, holds and releases. */
uint32_t avh_wheel_stage(void) {
    uint32_t stage = stock_wheel_stage();
    if (ready() && !stage && word(0xa05195fc) == 1) {
        uint32_t raw = word(0xa0519600), id = raw & 0xffffu;
        uint32_t button = id >= 0x61 && id <= 0x74 ? id - 0x60 :
                          id >= 0x81 && id <= 0x94 ? id - 0x80 + 20 : 0;
        if (button && raw >> 16 == 0x104) {
            uint32_t enabled = load(&state.wheel_capture);
            if (enabled)
                __atomic_compare_exchange_n(&state.wheel_capture, &enabled, button + 1,
                                            0, __ATOMIC_RELEASE, __ATOMIC_RELAXED);
        }
    }
    return stage;
}

/* Settings 81 and 82 have dedicated factory setters. Disallow unknown
 * encodings, and distinguish a configured adapter from an absent bank. */
static uint32_t wheel_config(void) {
    if (!input_model()) return 0;
    uint32_t mode = stock_radio_setting(81), family = stock_radio_setting(82);
    if (mode > 2 || family > 2 || !input_model()) return 0;
    return 0x8000u | family << 8 | mode;
}
extern void stock_wheel_assign(uint32_t key, uint32_t function);

enum { WHEEL_DETAIL = 62, WHEEL_COUNT = 40, WHEEL_HOLD_MS = 2000 };
static struct {
    uint32_t since, config, capture;
    uint8_t mode, keys[WHEEL_COUNT], armed;
} wheel_press;

/* Index 0..19 uses the first 20-key bank, then the second bank. These
 * identifiers are *inputs*, never the function assigned to a button. */
static uint8_t wheel_id(unsigned i) {
    return i < 20 ? 0x61u + i : 0x81u + i - 20;
}

static int wheel_function(uint32_t f) {
    /* Window 65 rows at a0085d8c, stride 28, byte 16. Exclude N/A (ff).
     * There is no write for an unknown or unassigned input. */
    static const uint8_t functions[] = {
        1, 0x3e, 4, 3, 0x3c, 8, 9, 6, 7, 0x13, 0x58, 0x15, 0x16, 0x14
    };
    for (unsigned i = 0; i < sizeof functions; ++i)
        if (functions[i] == f) return 1;
    return 0;
}

static int wheel_equal(const uint8_t *a, const uint8_t *b) {
    for (unsigned i = 0; i < WHEEL_COUNT; ++i)
        if (a[i] != b[i]) return 0;
    return 1;
}

static uint8_t wheel_read(uint8_t *keys) {
    if (!input_model()) return 0;
    uint32_t mode = stock_radio_setting(81);
    if (mode == 1) return 1; /* External adapter owns the key codes. */
    if (mode != 2) return 0;
    uint32_t family = stock_radio_setting(82);
    if (family != 1 && family != 2) return 0;
    /* 0x2038cd78 and 0x2038efd8 use the same 40 bytes. Require both
     * mirrors and the complete canonical input table before enabling edits. */
    uint32_t base = word(0xa040375c);
    if (!input_bank(0xa040375c, 3659 + WHEEL_COUNT) || base != word(0xa040375c)) return 0;
    const uint8_t *table = stock_wheel_table();
    if ((uintptr_t)table != 0xa0086290u) return 0;
    for (unsigned i = 0; i < WHEEL_COUNT; ++i) {
        if (table[i] != wheel_id(i)) return 0;
        keys[i] = table[WHEEL_COUNT + i];
    }
    if (!wheel_equal(keys, (const uint8_t *)(uintptr_t)(base + 3659)) ||
        base != word(0xa040375c) || !input_model() ||
        stock_radio_setting(81) != 2 || stock_radio_setting(82) != family) return 0;
    return family + 1;
}

static void wheel_telemetry(struct avh_telemetry *t) {
    uint32_t capture = load(&state.wheel_capture);
    t->wheel_button = capture ? capture - 1 : 0;
    t->wheel_config = wheel_config();
    t->wheel_mode = wheel_read(t->wheel_keys);
    if (t->wheel_mode < 2) avh_zero_bytes(t->wheel_keys, WHEEL_COUNT);
}

static int wheel_allowed(void) {
    return state.page == MATERIAL_PAGE_SETTINGS && (state.detail == WHEEL_DETAIL || state.detail == 54) &&
           state.input_contact && autoeq_idle() && input_granted(stock_front_source());
}

static void check_wheel_contact(int down) {
    if (down) {
        wheel_press.armed = 0;
        if (!wheel_allowed()) return;
        wheel_press.config = wheel_config();
        wheel_press.capture = load(&state.wheel_capture);
        wheel_press.mode = wheel_read(wheel_press.keys);
        wheel_press.since = stock_tick();
        wheel_press.armed = state.detail == 54 ? wheel_press.config != 0 : wheel_press.mode >= 2;
    } else if (wheel_press.armed) {
        uint8_t now[WHEEL_COUNT];
        if (!wheel_allowed() || wheel_press.config != wheel_config() ||
            wheel_press.capture != load(&state.wheel_capture) ||
            (state.detail == WHEEL_DETAIL && (wheel_read(now) != wheel_press.mode ||
             !wheel_equal(now, wheel_press.keys)))) wheel_press.armed = 0;
    }
}

/* Connection only. Keep both saved banks, including when switching back
 * from an adapter. Family 1/2 are the factory choices at 2044bdd0/2044be58. */
static uint32_t wheel_setup_action(uint32_t target, uint32_t previous) {
    if (!wheel_press.armed || state.detail != 54) return 0;
    wheel_press.armed = 0;
    uint32_t held = stock_tick() - wheel_press.since;
    if (held < WHEEL_HOLD_MS || held > 15000 || load(&state.pressed) || !wheel_allowed() ||
        !previous || previous != wheel_press.config || previous != wheel_config() ||
        target < 1 || target > 3) return 0;
    uint32_t mode = target == 1 ? 1 : 2, family = (previous >> 8) & 3;
    if (mode == 2 && target - 1 != family) {
        family = target - 1;
        stock_wheel_family_set(family);
        if (wheel_config() != (0x8000u | family << 8 | (previous & 3)) || !wheel_allowed())
            return 0;
    }
    if ((previous & 3) != mode) stock_wheel_connection_set(mode);
    return wheel_config() == (0x8000u | family << 8 | mode);
}

static uint32_t wheel_action(uint32_t target, uint32_t ticket) {
    unsigned i = ticket & 255u;
    if (!wheel_press.armed || state.detail != WHEEL_DETAIL) return 0;
    wheel_press.armed = 0;
    uint32_t held = stock_tick() - wheel_press.since;
    if (held < WHEEL_HOLD_MS || held > 15000 || i >= WHEEL_COUNT ||
        load(&state.pressed) || !wheel_allowed()) return 0;
    uint32_t prior = wheel_press.keys[i];
    if (ticket != (i | prior << 8 | (uint32_t)wheel_press.mode << 16) ||
        (!wheel_function(prior) && ((prior && prior != 0xffu) || wheel_press.capture != i + 2)) ||
        !wheel_function(target) || prior == target) return 0;
    uint8_t now[WHEEL_COUNT];
    if (wheel_read(now) != wheel_press.mode || !wheel_equal(now, wheel_press.keys) ||
        !wheel_allowed()) return 0;
    stock_wheel_assign(wheel_id(i), target);
    wheel_press.keys[i] = target;
    return wheel_read(now) == wheel_press.mode && wheel_equal(now, wheel_press.keys);
}
#endif
