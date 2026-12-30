/* Standalone host test of the same PIN path used by the ARM controller. */
#include <assert.h>
#include <string.h>
#include "../panel/port/avh811/bridge.h"

enum { AVH_SYS_MIN = 1, AVH_SYS_MAX = 34 };
static struct { uint32_t focus; } state = {31};
static uint8_t bank[0x481];
static unsigned unavailable, writes, rejected, busy, lost, popup;
static unsigned ready = 1, brake = 2, front = 1;
static unsigned cp, aa, ext, camera, first, other, connecting, busy1, busy2;
static unsigned stock_bt_ready(void) { return ready; }
static unsigned stock_parking_brake(void) { return brake; }
static unsigned stock_ext_mode(void) { return ext; }
static unsigned stock_carplay_active(void) { return cp; }
static unsigned stock_aap_connected(void) { return aa; }
static unsigned stock_cam_mode(void) { return camera; }
static unsigned stock_bt_call_slot(void) { return first; }
static unsigned stock_bt_other_call(void) { return other; }
static unsigned phone_busy(void) { return busy; }
static unsigned stock_bt_connect_busy(void) { return connecting; }
static unsigned stock_bt_busy1(void) { return busy1; }
static unsigned stock_bt_busy2(void) { return busy2; }
static unsigned stock_front_source(void) { return front; }
static int avh_source_interrupt_blocked(uint32_t cur) { return cur == 7 || rejected; }
static int grant_live(uint32_t root) { return root == 43 && !lost; }
static uint32_t load(const uint32_t *v) { return *v; }
static unsigned owner(void) { return popup ? 0 : 43; }
#include "../panel/port/avh811/pairing.h"

const uint8_t *stock_bt_control_bank(void) { return unavailable ? NULL : bank; }
int stock_bt_pin_set(const uint8_t *digits) {
    assert(digits[0] == '0');
    ++writes;
    return 0; /* A failed send must not trigger retries. */
}

static void attempt(uint8_t *digits, unsigned accepted) {
    unsigned before = writes;
    perform_pin_change(digits, 43, 31);
    assert(writes == before + accepted);
    assert(!memcmp(digits, (uint8_t[8]){0}, 8));
}

int main(void) {
    struct avh_telemetry t = {0};
    bank[0x480] = 1;
    read_pairing(&t);
    assert(t.bt_pin_ready == AVH_PIN_READY);
    for (unsigned len = 1; len <= 8; ++len) {
        uint8_t input[8] = {0};
        for (unsigned i = 0; i < len; ++i) input[i] = '0' + i;
        attempt(input, 1);
        attempt(input, 0);
    }
    attempt((uint8_t[8]){'0', 0, '1'}, 0);
    attempt((uint8_t[8]){'0', 'x'}, 0);
    attempt((uint8_t[8]){'0', 0xff}, 0);
    attempt((uint8_t[8]){1}, 0);
    for (unsigned i = 0; i < 256; ++i) {
        if (i == 1) continue;
        bank[0x480] = i;
        read_pairing(&t);
        assert(t.bt_pin_ready == (i == 3 ? AVH_PAIRING : AVH_PIN_BLOCKED));
        attempt((uint8_t[8]){'0'}, 0);
    }
    bank[0x480] = 1;
    unsigned *gates[] = { &ready, &brake, &front, &cp, &aa, &ext, &camera, &first,
        &other, &connecting, &busy1, &busy2, &busy, &unavailable, &lost, &popup,
        &rejected, &state.focus };
    for (unsigned i = 0; i < sizeof gates / sizeof *gates; ++i) {
        unsigned prev = *gates[i];
        *gates[i] = prev ? 0 : 1;
        attempt((uint8_t[8]){'0'}, 0);
        *gates[i] = prev;
    }
    front = 7;
    attempt((uint8_t[8]){'0'}, 0);
    front = 35;
    attempt((uint8_t[8]){'0'}, 0);
    assert(writes == 8);
}
