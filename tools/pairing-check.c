/* Standalone host test of the same PIN path used by the ARM controller. */
#include <assert.h>
#include <string.h>
#include "../panel/port/avh811/bridge.h"

enum { AVH_SYS_MIN = 1, AVH_SYS_MAX = 34 };
static struct {
    uint32_t focus, call_gap, page, detail, dial_route, dial_epoch;
    uint32_t bt_generation, bt_occupied, bt_hands_free;
    uint32_t telemetry_ms;
    uint32_t pair_phase, pair_serial, pair_code, pair_since, pair_shown, pair_dirty;
} state = {.focus = 31};
static uint8_t bank[0x500];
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

enum { MATERIAL_PAGE_SETTINGS = 4, HOME_ID = 43 };
struct native_action { uint32_t op; int32_t a, b; uint8_t number[33]; };
static unsigned slot = 2, second, hfp = 1, osd, replacement, submitted;
static unsigned stock_bt_hfp_slot(void) { return slot; }
static unsigned stock_bt_other_hfp(void) { return second; }
static unsigned stock_bt_hfp_state(void) { return hfp; }
static unsigned stock_window(void) { return popup ? 16 : HOME_ID; }
static unsigned stock_carplay_interrupt(void) { return cp; }
static unsigned stock_aap_interrupt(void) { return aa; }
static unsigned avh_vol_osd_flags(void) { return osd; }
static unsigned read_bt_devices(struct avh_telemetry *t) {
    assert(!t);
    return !replacement;
}
#include "../panel/port/avh811/dial.h"

int stock_bt_dial(const uint8_t *number) {
    assert(number[0] == '0' && number[1] == '0' && !number[32]);
    ++submitted;
    return 0; /* A rejected request must never arm a retry. */
}

static uint32_t issue_dial_ticket(void) {
    struct avh_telemetry t = {
        .bt_hfp_slot = 2, .bt_hfp_state = 1, .bt_generation = 3,
        .bt_pin_ready = AVH_PIN_READY, .front_source = 1,
    };
    read_dial(&t);
    assert((t.bt_call_token & 0xffff) == 0x302 && t.bt_call_token >> 16);
    return t.bt_call_token;
}

static void submit_dial(struct native_action *a, unsigned allowed) {
    unsigned before = submitted;
    perform_dial(a, HOME_ID, 31);
    assert(submitted == before + allowed);
    assert(!memcmp(a->number, (uint8_t[33]){0}, 33));
    assert(!dial_token());
}

static void test_dial(void) {
    front = 1;
    bank[0x485] = 1;
    bank[0x4dc] = 2;
    state.page = MATERIAL_PAGE_SETTINGS;
    state.detail = AVH_CALL_DETAIL;
    state.bt_generation = 3;
    state.bt_occupied = 2;
    state.bt_hands_free = 2;
    for (unsigned n = 0; n <= 33; ++n) {
        struct native_action a = {.a = issue_dial_ticket()};
        memset(a.number, '0', n);
        submit_dial(&a, n >= 2 && n <= 32);
        memset(a.number, '0', 2);
        submit_dial(&a, 0);
    }
    for (unsigned i = 0; i < 33; ++i) {
        struct native_action a = {.a = issue_dial_ticket(), .number = "00"};
        a.number[i] = '#';
        submit_dial(&a, 0);
    }
    struct native_action hole = {.a = issue_dial_ticket(), .number = "00\0" "0"};
    submit_dial(&hole, 0);
    struct native_action old = {.a = issue_dial_ticket() + 65536, .number = "00"};
    submit_dial(&old, 0);
    unsigned *gates[] = { &brake, &cp, &aa, &camera, &ext, &state.call_gap,
        &second, &slot, &hfp, &osd, &replacement, &lost, &popup, &state.focus,
        &state.page, &state.detail, &state.bt_occupied, &state.bt_generation, &state.bt_hands_free };
    for (unsigned i = 0; i < sizeof gates / sizeof *gates; ++i) {
        struct native_action a = {.a = issue_dial_ticket(), .number = "00"};
        unsigned prev = *gates[i];
        *gates[i] = prev ? 0 : 1;
        submit_dial(&a, 0);
        *gates[i] = prev;
    }
    assert(submitted == 31);
}

enum { TELEMETRY_POLL_MS = 1000 };
static uint32_t now;
static unsigned stock_tick(void) { return now; }
static int reserved(void) { return 1; }
static int camera_priority(void) { return camera != 0; }
static unsigned accepted, declined, prompts, results;
static int stock_bt_cmd(uint32_t cmd, uint32_t arg) {
    assert(cmd == 34 && arg == 0);
    ++declined;
    return 1;
}
static void stock_cam_prepare(void) {}
#include "../panel/port/avh811/pair_prompt.h"
static uint8_t ssp[7] = "012345";
const uint8_t *stock_bt_pair_digits(void) { return ssp; }
uint32_t stock_bt_pair_accept(void) { return ++accepted; }
uint32_t stock_pair_prompt(void) { return ++prompts; }
uint32_t stock_pair_result(uint32_t n) { assert(n >= 2 && n <= 5); return ++results; }

static uint32_t pair_ticket(void) {
    struct avh_telemetry t = {0};
    read_pair_prompt(&t);
    return t.pair_ticket;
}
static void answer(int32_t choice, uint32_t ticket, unsigned yes, unsigned no) {
    struct native_action a = {.op = AVH_ACT_BT_PAIR, .a = choice, .b = (int32_t)ticket};
    unsigned y = accepted, n = declined;
    perform_pair(&a, 43, 31);
    assert(accepted == y + yes && declined == n + no);
}
static void test_pair_prompt(void) {
    struct avh_telemetry t = {0};
    lost = popup = camera = 0;
    now = 5000;
    /* Shown here, with the leading zero kept by the six-digit format. */
    avh_pair_prompt();
    assert(!prompts && pair_changed(now) && !pair_changed(now));
    assert(state.telemetry_ms == now - TELEMETRY_POLL_MS);
    read_pair_prompt(&t);
    assert((t.pair_ticket & 255) == AVH_PAIR_CONFIRM && t.pair_code == 12345);
    /* Wrong choice, old ticket, changed digits, lost screen and focus. */
    uint32_t ticket = pair_ticket();
    answer(0, ticket, 0, 0);
    answer(3, ticket, 0, 0);
    answer(1, 0, 0, 0);
    answer(1, ticket + 256, 0, 0);
    answer(1, ticket + 1, 0, 0);
    unsigned *gates[] = {&lost, &popup};
    for (unsigned i = 0; i < 2; ++i) {
        *gates[i] = 1;
        answer(1, ticket, 0, 0);
        *gates[i] = 0;
    }
    ++state.focus;
    answer(1, ticket, 0, 0);
    --state.focus;
    ssp[5] = '6';
    answer(1, ticket, 0, 0);
    /* A replaced code becomes a new question. */
    pair_watch(now);
    assert(pair_ticket() != ticket && state.pair_code == 12346);
    answer(1, ticket, 0, 0);
    ticket = pair_ticket();
    answer(1, ticket, 1, 0);
    answer(1, ticket, 0, 0);
    answer(2, ticket, 0, 0);
    assert(state.pair_phase == AVH_PAIR_WORKING && !state.pair_code);
    avh_pair_result(4);
    assert(state.pair_phase == AVH_PAIR_DONE && !results);
    now += PAIR_RESULT_MS;
    pair_watch(now);
    assert(!pair_ticket());
    /* A late result of a declined request stays silent. */
    avh_pair_prompt();
    avh_pair_result(3);
    assert(state.pair_phase == AVH_PAIR_CONFIRM);
    answer(2, pair_ticket(), 0, 1);
    avh_pair_result(2);
    avh_pair_result(4);
    assert(!pair_ticket() && !results);
    /* The phone gives up first. */
    avh_pair_prompt();
    avh_pair_result(2);
    assert(state.pair_phase == AVH_PAIR_FAILED);
    avh_pair_result(5);
    assert(!pair_ticket());
    /* No answer: refused once. */
    avh_pair_prompt();
    unsigned n = declined;
    now += PAIR_CONFIRM_MS;
    pair_watch(now);
    pair_watch(now);
    assert(declined == n + 1 && state.pair_phase == AVH_PAIR_FAILED);
    now += PAIR_RESULT_MS;
    pair_watch(now);
    /* Pioneer asks when Home is gone, but never over the camera. */
    avh_pair_prompt();
    pair_watch(now);
    lost = camera = 1;
    now += PAIR_HANDOVER_MS;
    pair_watch(now);
    assert(!prompts && state.pair_phase == AVH_PAIR_CONFIRM);
    camera = 0;
    pair_watch(now);
    pair_watch(now);
    assert(prompts == 1 && !pair_ticket());
    avh_pair_prompt();
    avh_pair_result(4);
    assert(prompts == 2 && results == 1 && !pair_ticket());
    lost = 0;
    /* Missing digits are reported as such, never as a code. */
    memset(ssp, 0, sizeof ssp);
    avh_pair_prompt();
    assert(state.pair_code == AVH_PAIR_NO_CODE);
    now += PAIR_CONFIRM_MS;
    pair_watch(now);
    now += PAIR_RESULT_MS;
    pair_watch(now);
    assert(!pair_ticket());
}

int main(void) {
    test_pair_prompt();
    declined = 0;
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
    test_dial();
}
