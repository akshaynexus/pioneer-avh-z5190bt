/* India 8.11 TA screen, AVH file offsets 0x41f55c..0x41ff24.
 * Distance bytes are 2.5 cm steps. Never send a local distance/profile. */
#ifndef AVH811_ALIGNMENT_H
#define AVH811_ALIGNMENT_H

static int autoeq_idle(void);
extern uint32_t stock_ta_fl(void);
extern uint32_t stock_ta_fr(void);
extern uint32_t stock_ta_rl(void);
extern uint32_t stock_ta_rr(void);
extern uint32_t stock_ta_sub(void);

enum { TA_EDIT = 0x80, TA_MAX = 140, TA_SWITCH = 6, TA_TIMEOUT_MS = 1500, TA_REFRESH_MS = 120 };
struct ta_reading {
    uint8_t mode, position, enabled, rear, sub, steps[5];
};

/* Block another relative step until the receiver echoes the requested value.
 * If it declines the edit, allow a fresh tap after timeout. Never retry. */
static struct {
    uint32_t since;
    uint8_t field, target, mode, position;
} ta_wait;

static void ta_sample(struct ta_reading *s) {
    s->mode = stock_speaker_mode();
    s->position = stock_listen_pos();
    s->enabled = stock_ta_mode();
    s->rear = stock_rear_out();
    s->sub = stock_sub_enabled();
    s->steps[0] = stock_ta_fl();
    s->steps[1] = stock_ta_fr();
    s->steps[2] = stock_ta_rl();
    s->steps[3] = stock_ta_rr();
    s->steps[4] = stock_ta_sub();
}

/* Reject torn STSMNG reads. Only the two front seats have a verified
 * alignment editor (0x41d2ac). Raw 1 = off, 2 = on (0x41fb70, 0x2860d0). */
static uint8_t ta_read(struct ta_reading *s, uint32_t now) {
    struct ta_reading first;
    ta_sample(&first);
    ta_sample(s);
    if (first.mode != s->mode || first.position != s->position ||
        first.enabled != s->enabled || first.rear != s->rear || first.sub != s->sub ||
        (s->mode != AVH_MODE_STANDARD && s->mode != AVH_MODE_NETWORK) ||
        (s->position != 2 && s->position != 3) || (s->enabled != 1 && s->enabled != 2))
        return 0;
    uint8_t mask = 0;
    for (unsigned i = 0; i < 5; ++i) {
        if (first.steps[i] != s->steps[i]) return 0;
        if (s->steps[i] > TA_MAX || (i == 4 && s->sub != AVH_SUB_STATE_ON) ||
            ((i == 2 || i == 3) && s->mode == AVH_MODE_STANDARD &&
             s->rear != AVH_REAR_OUT_FULL))
            continue;
        mask |= 1u << i;
    }
    if (ta_wait.field) {
        uint8_t echo = ta_wait.field == TA_SWITCH ? s->enabled : s->steps[ta_wait.field - 1];
        if (now - ta_wait.since < TA_TIMEOUT_MS &&
            (s->mode != ta_wait.mode || s->position != ta_wait.position || echo != ta_wait.target))
            return mask;
        ta_wait.field = 0;
    }
    /* The stage lock also covers time alignment (stock menu at file
     * 0x3e9728 and 0x3e996c). A valid distance alone grants no write. */
    uint32_t ready = stock_stage_ready(), allowed = 0;
    if ((ready == 1 || ready == 2) && stock_ext_mode() == 0 &&
        autoeq_idle() && !stock_audio_level_blocked())
        (void)stock_audio_can_stage(&allowed);
    if (allowed == 1 && stock_stage_ready() == ready && stock_speaker_mode() == s->mode)
        mask |= TA_EDIT;
    return mask;
}

static void ta_telemetry(struct avh_telemetry *t, uint32_t now) {
    t->ta_mask = 0;
    struct ta_reading s;
    uint8_t mask = ta_read(&s, now);
    if (!mask || s.mode != t->speaker_mode || s.enabled != t->ta_mode ||
        s.position != t->listen_pos + 1 || s.rear != t->rear_out || t->ext_mode)
        return;
    t->ta_mask = mask;
    for (unsigned i = 0; i < 5; ++i)
        t->ta_steps[i] = s.steps[i];
}

static uint32_t ta_action(uint32_t op, uint32_t arg, uint32_t expected, uint32_t now) {
    struct ta_reading s;
    uint8_t mask = ta_read(&s, now);
    if (!(mask & TA_EDIT) || !avh_sound_queue_ready()) return 0;
    /* The touch targets one layout, seat and starting value. Never rebase
     * a queued edit onto another driver or another speaker assignment. */
    uint32_t context = (s.mode << 16) | ((s.position - 1u) << 8);
    uint32_t sent;
    uint8_t field, target;
    if (op == AVH_ACT_TA_SET) {
        if (expected != (context | s.enabled) || arg != 3u - s.enabled) return 0;
        field = TA_SWITCH;
        target = arg;
        sent = stock_audio_cmd(arg == 2 ? 23 : 24, 0);
    } else {
        unsigned ch = arg / 2;
        if (op != AVH_ACT_TA_STEP || ch >= 5 || s.enabled != 2 || !(mask & (1u << ch)) ||
            expected != (context | s.steps[ch])) return 0;
        int next = s.steps[ch] + ((arg & 1) ? 1 : -1);
        if (next < 0 || next > TA_MAX) return 0;
        /* 0x41eb60: selector 0 is TA. Selector 1 would change speaker level. */
        uint8_t payload[3] = {0, (uint8_t)(s.mode - 1), (uint8_t)arg};
        field = ch + 1;
        target = next;
        sent = stock_audio_value(AVH_VAL_SPEAKER_STEP, 3, payload, 0);
    }
    if (sent == 1) {
        ta_wait.since = now;
        ta_wait.field = field;
        ta_wait.target = target;
        ta_wait.mode = s.mode;
        ta_wait.position = s.position;
    }
    return sent;
}
#endif
