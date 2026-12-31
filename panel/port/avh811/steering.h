/* Existing direct-wired button assignments only. Window 65's calibration
 * timer, learning-state changes and clear-all command are not invoked. */
#ifndef AVH811_STEERING_H
#define AVH811_STEERING_H
extern const uint8_t *stock_wheel_table(void);
extern void stock_wheel_assign(uint32_t key, uint32_t function);

enum { WHEEL_DETAIL = 62, WHEEL_COUNT = 40, WHEEL_HOLD_MS = 2000 };
static struct {
    uint32_t since;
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
    t->wheel_mode = wheel_read(t->wheel_keys);
    if (t->wheel_mode < 2) avh_zero_bytes(t->wheel_keys, WHEEL_COUNT);
}

static int wheel_allowed(void) {
    return state.page == MATERIAL_PAGE_SETTINGS && state.detail == WHEEL_DETAIL &&
           state.input_contact && autoeq_idle() && input_granted(stock_front_source());
}

static void check_wheel_contact(int down) {
    if (down) {
        wheel_press.armed = 0;
        if (!wheel_allowed()) return;
        wheel_press.mode = wheel_read(wheel_press.keys);
        wheel_press.since = stock_tick();
        wheel_press.armed = wheel_press.mode >= 2;
    } else if (wheel_press.armed) {
        uint8_t now[WHEEL_COUNT];
        if (!wheel_allowed() || wheel_read(now) != wheel_press.mode ||
            !wheel_equal(now, wheel_press.keys)) wheel_press.armed = 0;
    }
}

static uint32_t wheel_action(uint32_t target, uint32_t ticket) {
    unsigned i = ticket & 255u;
    if (!wheel_press.armed) return 0;
    wheel_press.armed = 0;
    uint32_t held = stock_tick() - wheel_press.since;
    if (held < WHEEL_HOLD_MS || held > 15000 || i >= WHEEL_COUNT ||
        load(&state.pressed) || !wheel_allowed()) return 0;
    uint32_t prior = wheel_press.keys[i];
    if (ticket != (i | prior << 8 | (uint32_t)wheel_press.mode << 16) ||
        !wheel_function(prior) || !wheel_function(target) || prior == target) return 0;
    uint8_t now[WHEEL_COUNT];
    if (wheel_read(now) != wheel_press.mode || !wheel_equal(now, wheel_press.keys) ||
        !wheel_allowed()) return 0;
    stock_wheel_assign(wheel_id(i), target);
    wheel_press.keys[i] = target;
    return wheel_read(now) == wheel_press.mode && wheel_equal(now, wheel_press.keys);
}
#endif
