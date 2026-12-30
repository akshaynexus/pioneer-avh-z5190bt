/* CVJ2791-G 8.11, Task 31 only. See docs/NATIVE-PAIRING.md. */
#ifndef AVH811_PAIRING_H
#define AVH811_PAIRING_H

extern const uint8_t *stock_bt_control_bank(void);
extern int stock_bt_pin_set(const uint8_t *digits);

enum { AVH_PIN_BLOCKED = 0, AVH_PIN_READY = 1, AVH_PAIRING = 2 };

static unsigned pairing_status(void) {
    if (stock_bt_ready() != 1) return AVH_PIN_BLOCKED;
    const uint8_t *bank = stock_bt_control_bank();
    if (!bank) return AVH_PIN_BLOCKED;
    /* Stock's pairing phase translation at 0x203ba9b0. Never touch the
     * remote address or the numeric comparison bytes. */
    unsigned phase = bank[0x480];
    if (phase == 3) return AVH_PAIRING;
    if (phase != 1 || stock_parking_brake() != 2 || stock_ext_mode() != 0 ||
        stock_carplay_active() != 0 || stock_aap_connected() != 0 ||
        stock_cam_mode() != 0 || phone_busy() || stock_bt_call_slot() != 0 ||
        stock_bt_other_call() != 0 || stock_bt_connect_busy() != 0 ||
        stock_bt_busy1() != 0 || stock_bt_busy2() != 0)
        return AVH_PIN_BLOCKED;
    uint32_t front = stock_front_source();
    return front >= AVH_SYS_MIN && front <= AVH_SYS_MAX &&
           !avh_source_interrupt_blocked(front) ? AVH_PIN_READY : AVH_PIN_BLOCKED;
}

static void read_pairing(struct avh_telemetry *t) {
    t->bt_pin_ready = pairing_status();
}

static void erase_pin(uint8_t *digits) {
    volatile uint8_t *out = digits;
    for (unsigned i = 0; i < 8; ++i) out[i] = 0;
}

static void perform_pin_change(uint8_t *digits, uint32_t root, uint32_t focus) {
    unsigned n = 0;
    while (n < 8 && digits[n] >= '0' && digits[n] <= '9') ++n;
    int valid = n != 0;
    for (; n < 8; ++n) valid &= digits[n] == 0;
    if (valid && pairing_status() == AVH_PIN_READY &&
        grant_live(root) && load(&state.focus) == focus && owner() == root) {
        /* The stock setter copies eight bytes synchronously. Its return
         * value is not an acknowledgement from the Bluetooth module. */
        (void)stock_bt_pin_set(digits);
    }
    erase_pin(digits);
}
#endif
