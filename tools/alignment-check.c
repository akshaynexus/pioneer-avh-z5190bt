/* Standalone guard tests. See docs/TIME-ALIGNMENT.md for build and stock offsets. */
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "../panel/port/avh811/bridge.h"
static unsigned queue_ready = 1;
#define AVH_SOUND_QUEUE_READY() queue_ready
#include "../panel/port/avh811/sound.h"
extern uint32_t stock_ext_mode(void);
#include "../panel/port/avh811/alignment.h"

static struct ta_reading live = {1, 2, 2, 1, 2, {40, 41, 42, 43, 44}};
static unsigned ext, locked, measuring, torn, calls, command, step;
static int autoeq_idle(void) { return !measuring; }
uint32_t stock_speaker_mode(void) { return live.mode; }
uint32_t stock_listen_pos(void) { return live.position; }
uint32_t stock_ta_mode(void) { return live.enabled; }
uint32_t stock_rear_out(void) { return live.rear; }
uint32_t stock_sub_enabled(void) { return live.sub; }
uint32_t stock_ta_fl(void) { return live.steps[0]; }
uint32_t stock_ta_fr(void) { return live.steps[1]; }
uint32_t stock_ta_rl(void) { return live.steps[2]; }
uint32_t stock_ta_rr(void) { return live.steps[3]; }
uint32_t stock_ta_sub(void) { return torn ? torn++ : live.steps[4]; }
uint32_t stock_ext_mode(void) { return ext; }
uint32_t stock_audio_level_blocked(void) { return locked; }
static uint32_t ready = 1, editable = 1;
uint32_t stock_stage_ready(void) { return ready; }
int32_t stock_audio_can_stage(uint32_t *allowed) {
    *allowed = editable;
    return 0;
}
uint32_t stock_audio_cmd(uint8_t cmd, uint8_t flag) {
    assert((cmd == 23 || cmd == 24) && flag == 0);
    ++calls;
    command = cmd;
    return 1;
}
uint32_t stock_audio_value(uint8_t kind, uint8_t len, const uint8_t *p, uint8_t flag) {
    assert(kind == 3 && len == 3 && !flag);
    assert(p[0] == 0 && p[1] == live.mode - 1 && p[2] <= 9);
    ++calls;
    step = p[2];
    return 1;
}

int main(void) {
    struct avh_telemetry t = {.speaker_mode = 1, .listen_pos = 1, .ta_mode = 2, .rear_out = 1};
    ta_telemetry(&t, 0);
    assert(t.ta_mask == 0x9f && !memcmp(live.steps, t.ta_steps, 5) && !calls);
    const unsigned seat = 0x10100;
    ready = 0;
    assert(!ta_action(81, 1, seat | 40, 0));
    ready = 2;
    editable = 0;
    assert(!ta_action(80, 1, seat | 2, 0));
    assert(!ta_action(81, 1, seat | 40, 0));
    editable = 1;
    assert(!ta_action(80, 2, seat | 2, 0)); /* Already enabled. */
    assert(!ta_action(80, 1, seat | 1, 0)); /* Stale state. */
    assert(!ta_action(81, 1, seat | 41, 0)); /* Stale distance. */
    assert(!ta_action(81, 1, 0x10228, 0)); /* Stale seat. */
    assert(!ta_action(81, 1, 0x20128, 0)); /* Stale layout. */
    assert(!ta_action(81, 10, seat | 40, 0));
    assert(!ta_action(81, UINT32_MAX, seat | 40, 0));
    assert(!ta_action(81, 1, UINT32_MAX, 0));
    assert(!ta_action(80, 257, seat | 2, 0));
    live.position = 4;
    assert(!ta_action(80, 1, 0x10302, 0));
    live.position = 2;
    live.mode = 0;
    assert(!ta_action(81, 1, 0x128, 0));
    live.mode = 1;
    live.rear = 2;
    assert(!ta_action(81, 5, seat | 42, 0));
    live.sub = 1;
    assert(!ta_action(81, 9, seat | 44, 0));
    ta_telemetry(&t, 0); /* Mismatched assignment must invalidate the report. */
    assert(!t.ta_mask);
    live.rear = 1;
    live.sub = 2;
    torn = 1;
    assert(!ta_action(81, 1, seat | 40, 0));
    torn = 0;
    locked = 1;
    assert(!ta_action(81, 1, seat | 40, 0));
    locked = 0;
    ext = 3;
    assert(!ta_action(80, 1, seat | 2, 0));
    ext = 0;
    measuring = 1;
    assert(!ta_action(81, 1, seat | 40, 0));
    assert(!ta_action(80, 1, seat | 2, 0));
    measuring = 0;
    queue_ready = 0;
    assert(!ta_action(81, 1, seat | 40, 0));
    queue_ready = 1;
    live.steps[0] = 0;
    assert(!ta_action(81, 0, seat, 0));
    live.steps[0] = 140;
    assert(!ta_action(81, 1, seat | 140, 0));
    live.steps[0] = 141;
    assert(!ta_action(81, 0, seat | 141, 0));
    live.steps[0] = 40;
    assert(!calls);

    assert(ta_action(80, 1, seat | 2, 10) && command == 24);
    assert(!ta_action(80, 1, seat | 2, 11));
    live.enabled = 1;
    live.position = 3;
    assert(!ta_action(80, 2, 0x10201, 12)); /* An echo from the other seat cannot unlock. */
    live.position = 2;
    assert(!ta_action(81, 1, seat | 40, 12));
    assert(ta_action(80, 2, seat | 1, 13) && command == 23);
    live.enabled = 2;
    for (unsigned mode = 1; mode <= 2; ++mode) {
        live.mode = mode;
        live.position = mode + 1;
        if (mode == 2) live.rear = 2; /* Mid channels don't use Standard's rear assignment. */
        for (unsigned code = 0; code < 10; ++code) {
            unsigned ch = code / 2;
            unsigned expected = (mode << 16) | (mode << 8) | live.steps[ch];
            assert(ta_action(81, code, expected, mode * 20 + code) && step == code);
            assert(!ta_action(81, code, expected, mode * 20 + code));
            live.steps[ch] += (code & 1) ? 1 : -1;
            struct ta_reading confirmed;
            assert(ta_read(&confirmed, mode * 20 + code) == 0x9f);
            assert(confirmed.steps[ch] == live.steps[ch]);
        }
    }
    assert(calls == 22);
    assert(ta_action(81, 1, 0x20228, 100));
    assert(!ta_action(81, 1, 0x20228, 1599));
    assert(ta_action(81, 1, 0x20228, 1600));
    assert(calls == 24);
    puts("TA switch, 20 step packets, guards, readback and timeout passed.");
}
