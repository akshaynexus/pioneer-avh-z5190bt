/* Source 2 program-type search, India 8.11. See docs/NATIVE-RADIO.md.
 * Always use the receiver's confirmed group. The current station's PTY
 * is a separate field and cannot authorize a search. */
#ifndef AVH811_RADIO_PTY_H
#define AVH811_RADIO_PTY_H

extern uint32_t stock_radio_pty_group(void);

/* The ticket is front, mode, FM bank and category, low byte first.
 * Mode 1 represents an idle tuner. 145 and 9 are the receiver's PTY
 * picker and search statuses from event 59. */
static uint32_t radio_pty_read(void) {
    if (!input_model() || !avh_radio_route_live() || !avh_source_eligible(MATERIAL_RADIO) ||
        stock_radio_band_type() != 1) return 0;
    uint32_t sub = stock_radio_subband(), mode = avh_radio_pty_mode();
    uint32_t operation = avh_radio_raw_operation();
    if (!sub || sub > 3 || (mode != 0 && mode != 145 && mode != 9) ||
        operation > 9 || operation == 2 || (mode != 9 && operation)) return 0;
    uint32_t group = mode ? stock_radio_pty_group() : 0;
    if (group > 4 || (mode && group != stock_radio_pty_group()) ||
        mode != avh_radio_pty_mode() || operation != avh_radio_raw_operation() ||
        sub != stock_radio_subband() || stock_radio_band_type() != 1 ||
        !avh_radio_route_live()) return 0;
    return AVH_SYS_RADIO | (mode ? mode : 1u) << 8 | sub << 16 | group << 24;
}

static int radio_pty_poll(uint32_t now, uint32_t front) {
    if (front != AVH_SYS_RADIO || now - radio_pty_wait.ms >= 2000)
        radio_pty_wait.ticket = 0;
    if (front != AVH_SYS_RADIO) return 0;
    uint32_t mode = avh_radio_pty_mode();
    return mode == 9 || mode == 145 || radio_pty_wait.ticket;
}

/* Don't run a search against the previous group while a change is in
 * flight. A timeout permits a fresh user request and sends nothing. */
static int radio_pty_pending(uint32_t ticket) {
    if (radio_pty_wait.ticket && (radio_pty_wait.ticket != ticket ||
        stock_tick() - radio_pty_wait.ms >= 2000)) radio_pty_wait.ticket = 0;
    return radio_pty_wait.ticket != 0;
}

static int radio_pty_telemetry(struct avh_telemetry *t) {
    uint32_t ticket = radio_pty_read();
    int waiting = radio_pty_pending(ticket);
    if (!ticket) return 0;
    t->radio_pty_mode = (uint8_t)(ticket >> 8);
    t->radio_pty_group = (uint8_t)(ticket >> 24);
    if (waiting) t->radio_pty_group |= 0x80;
    if (t->radio_pty_mode == 1 && !waiting) return 0;
    t->radio_family = 1;
    t->radio_subband = (uint8_t)(ticket >> 16);
    return 1;
}

static uint32_t radio_pty_action(uint32_t action, uint32_t ticket) {
    uint32_t mode = (ticket >> 8) & 255u, group = ticket >> 24, op, arg;
    switch (action) {
    case 1: /* Enter the picker, 0x2053d83c. */
        if (mode != 1 || group) return 0;
        op = 30; arg = 2; break;
    case 2: case 3: case 4: /* Up, Down, Search, 0x2054a318..0x2054a370. */
        if (mode != 145 || !group || group > 4) return 0;
        op = action == 2 ? 39u : action == 3 ? 38u : 36u;
        arg = action == 3 ? 2u : 1u;
        break;
    case 5: /* Cancel search, 0x2054a08c. */
        if (mode != 9) return 0;
        op = 37; arg = 0; break;
    case 6: /* Close picker, 0x2054a0b0. */
        if (mode != 145) return 0;
        op = 31; arg = 0; break;
    default: return 0;
    }
    if (!ticket || (state.radio_settings_contact && state.radio_settings_contact != ticket) ||
        radio_pty_read() != ticket || radio_pty_pending(ticket) ||
        !input_granted(AVH_SYS_RADIO) || radio_pty_read() != ticket) return 0;
    if (stock_radio_cmd(op, arg) != 1) return 0;
    radio_pty_wait.ticket = ticket;
    radio_pty_wait.ms = stock_tick();
    return 1;
}
#endif
