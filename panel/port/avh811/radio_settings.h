/* India 8.11 radio menu 9. See docs/NATIVE-RADIO.md for the stock
 * callbacks, option order and active-source gates. */
#ifndef AVH811_RADIO_SETTINGS_H
#define AVH811_RADIO_SETTINGS_H

extern uint32_t stock_radio_setting(uint32_t key);

#include "radio_pty.h"

/* Only these configuration keys and class 40 requests are reachable.
 * Local uses the same status byte on both bands, with different ranges. */
struct radio_option {
    uint8_t key, family, limit, command[5];
};
static const struct radio_option radio_options[] = {
    {97, 0, 2, {10, 11}},            /* FM step 50, 100 kHz */
    {98, 0, 2, {12, 13}},            /* AM step 9, 10 kHz */
    {93, 1, 5, {31, 32, 33, 34, 35}}, /* FM local Off, levels 1..4 */
    {93, 2, 3, {31, 32, 33}},        /* AM local Off, levels 1..2 */
    {94, 1, 2, {15, 14}},            /* Regional Off, On */
    {96, 1, 2, {17, 16}},            /* Alternative frequency */
    {95, 0, 2, {9, 8}},              /* Auto PI */
    {101, 1, 2, {22, 21}},           /* Alarm */
    {99, 1, 2, {28, 27}},            /* Traffic */
    {100, 1, 2, {30, 29}},           /* News */
};
_Static_assert(sizeof radio_options / sizeof radio_options[0] ==
               AVH_ACT_RADIO_NEWS - AVH_ACT_RADIO_FM_STEP + 1, "radio action range");
_Static_assert(sizeof radio_options / sizeof radio_options[0] ==
               sizeof ((struct avh_telemetry *)0)->radio_settings, "radio telemetry range");

/* The stock menu gate at 0x204e8df8 enables step and Auto PI on source
 * 1 (Off), Local on Radio and RDS/interrupts on FM. Ignore HD and the
 * other regional AM families. Check the same route around each sample. */
static int radio_settings_live(uint32_t front, uint32_t family, uint32_t sub) {
    if (!input_model() || stock_front_source() != front ||
        !avh_source_eligible(MATERIAL_RADIO)) return 0;
    if (front == 1) return !family && !sub && stock_front_source() == 1;
    return front == AVH_SYS_RADIO &&
           ((family == 1 && sub >= 1 && sub <= 3) || (family == 2 && sub <= 2)) &&
           avh_radio_route_live() &&
           avh_radio_operation() == 0 && stock_radio_band_type() == family &&
           stock_radio_subband() == sub;
}

/* Ordinary telemetry pauses during a contact. Retain loss of the active
 * band, brake or tuner even if it returns before the release report. */
static uint32_t radio_settings_route(void) {
    uint32_t front = stock_front_source();
    if ((front != 1 && front != AVH_SYS_RADIO) || stock_parking_brake() != 2 ||
        stock_ext_mode() || stock_cam_mode()) return UINT32_MAX;
    if (front == 1) return front;
    uint32_t mode = avh_radio_pty_mode();
    if (mode == 145 || mode == 9) {
        uint32_t ticket = radio_pty_read();
        return ticket ? ticket : UINT32_MAX;
    }
    if (avh_radio_operation() != 0 || !avh_radio_route_live()) return UINT32_MAX;
    return front | stock_radio_band_type() << 8 | stock_radio_subband() << 16;
}

static void radio_settings_telemetry(struct avh_telemetry *t) {
    uint32_t front = t->front_source;
    if (front != AVH_SYS_RADIO) radio_pty_wait.ticket = 0;
    if (front != 1 && front != AVH_SYS_RADIO) return;
    uint32_t family = front == 1 ? 0 : stock_radio_band_type();
    uint32_t sub = front == 1 ? 0 : stock_radio_subband();
    if (front == AVH_SYS_RADIO && radio_pty_telemetry(t)) return;
    if (!radio_settings_live(front, family, sub)) return;
    for (unsigned i = 0; i < sizeof t->radio_settings; ++i) {
        const struct radio_option *r = &radio_options[i];
        if (r->family != family) continue;
        uint32_t raw = stock_radio_setting(r->key);
        if (raw >= 1 && raw <= r->limit) t->radio_settings[i] = raw;
    }
    if (!radio_settings_live(front, family, sub)) {
        avh_zero_bytes(t->radio_settings, sizeof t->radio_settings);
        return;
    }
    t->radio_family = family;
    t->radio_subband = sub;
}

static uint32_t radio_settings_action(uint32_t op, uint32_t target, uint32_t stamp) {
    if (op < AVH_ACT_RADIO_FM_STEP || op > AVH_ACT_RADIO_NEWS) return 0;
    const struct radio_option *r = &radio_options[op - AVH_ACT_RADIO_FM_STEP];
    uint32_t expected = stamp & 255u, front = (stamp >> 8) & 255u;
    uint32_t family = (stamp >> 16) & 255u, sub = stamp >> 24;
    if (!target || target > r->limit || !expected || expected > r->limit ||
        target == expected || family != r->family ||
        (state.radio_settings_contact && state.radio_settings_contact != (stamp >> 8)) ||
        !radio_settings_live(front, family, sub) || stock_radio_setting(r->key) != expected ||
        !input_granted(front) || !radio_settings_live(front, family, sub) ||
        stock_radio_setting(r->key) != expected) return 0;
    return stock_cam_cmd(r->command[target - 1], 0);
}
#endif
