/* AVD1 uses the existing service-16 ISC callback and never sends stock Linux
 * a probe. Task 31 owns all state except the atomic mailbox. */
#include "../../../linux-dap/avh_diag.h"

enum {
    LINK_EVENTS = 16, LINK_STATE_BYTES = 9,
    LINK_GAP_MS = 100, LINK_QUERY_MS = 2000, LINK_EXPIRE_MS = 7000
};

static struct {
    struct { uint32_t value; uint8_t tag, a, b; } events[LINK_EVENTS];
    uint32_t mailbox, report, answered, sent_ms, query_ms, serial;
    uint8_t head, count, seq, dirty, state[LINK_STATE_BYTES];
} lnk;

/* Allow-list only events with known numeric fields.
 * Neither generic action arguments nor pairing/phone buffers belong here. */
static void linux_link_note(uint8_t tag, uint8_t a, uint8_t b, uint32_t value) {
    switch (tag) {
    case AVH_LOG_SOURCE_SELECT: case AVH_LOG_SOURCE_REJECT:
    case AVH_LOG_VOLUME_OSD: case AVH_LOG_VOLUME_CMD: case AVH_LOG_LIGHT:
    case AVH_LOG_BT_EVENT: case AVH_LOG_ISC_LOG_EXPORT: case LINK_TAG_LIGHT_ERROR:
    case AVH_LOG_OPEN: case AVH_LOG_RELEASE:
    case AVH_LOG_PIONEER_ENTER: case AVH_LOG_PIONEER_RETURN:
    case AVH_LOG_KEY: case AVH_LOG_STEERING: case AVH_LOG_WINDOW:
    case AVH_LOG_BUTTON: case AVH_LOG_FRAMES: case AVH_LOG_COPY:
    case LINK_TAG_OFF: case LINK_TAG_WAIT: case LINK_TAG_HOME:
        break;
    default: return;
    }
    unsigned slot = (lnk.head + lnk.count) % LINK_EVENTS;
    lnk.events[slot].value = value;
    lnk.events[slot].tag = tag;
    lnk.events[slot].a = a;
    lnk.events[slot].b = b;
    if (lnk.count < LINK_EVENTS)
        ++lnk.count;
    else
        lnk.head = (uint8_t)((lnk.head + 1) % LINK_EVENTS);
}

/* Material is off for this boot. Its reason still has to reach the log, so
 * avh_drain keeps polling until the queue is empty. A Rust stack overflow may
 * have run into this block. Drop it instead of trusting its indices. */
static void linux_link_retired(uint8_t reason, uint32_t value) {
    if (*__stack_floor != GUARD) avh_zero_bytes((uint8_t *)&lnk, sizeof lnk);
    linux_link_note(LINK_TAG_OFF, reason, 0, value);
}
static int linux_link_busy(void) { return lnk.count != 0; }

/* ISC task. Atomically replace the pending query with a single reply. Bit
 * 31 marks a report, including an explicit "unknown". Cancellation cannot
 * race a separate publication step. Never grant a volume ticket. */
static int linux_link_receive(const uint8_t *p) {
    if (!diag_valid(p) || p[4] != DIAG_NET) return 0;
    uint32_t seq = vol_get(p + 9);
    if (seq && !(seq & 0x80000000u) && !p[13] &&
        p[5] <= 15 && p[6] <= 3 && p[7] <= 2 && p[8] <= 10)
        __atomic_compare_exchange_n(&lnk.mailbox, &seq, 0x80000000u | vol_get(p + 5),
                                    0, __ATOMIC_RELEASE, __ATOMIC_RELAXED);
    return 1;
}

static int linux_link_send(uint32_t now, uint8_t *p, uint8_t kind) {
    diag_seal(p, kind);
    lnk.sent_ms = now;
    return stock_isc_send(0, 0xd4, DIAG_LENGTH, p, 0) == 0;
}

/* Reuse the validated telemetry sample. No second Bluetooth, volume or
 * steering read, and no pointer to the transient snapshot survives. */
static void linux_link_snapshot(const struct avh_telemetry *t) {
    if (word(0xa01b991cu) < DIAG_MIN_LINUX) return;
    uint8_t sample[LINK_STATE_BYTES] = {
        t->front_source, t->ext_mode,
        (uint8_t)(t->bt_connected | (t->bt_play_state & 3) << 1 |
                  (t->bt_audio_en == AVH_BT_AUDIO_ENABLED) << 3 | t->bt_active_slot << 4),
        t->master_vol, t->mute_state, (uint8_t)avh_light_illumination(),
        t->backlight_duty, (uint8_t)state.brightness, t->wheel_mode
    };
    for (unsigned i = 0; i < LINK_STATE_BYTES; ++i) {
        if (lnk.state[i] != sample[i]) lnk.dirty = 1;
        lnk.state[i] = sample[i];
    }
}

static void linux_link_record(uint32_t now) {
    uint8_t p[DIAG_LENGTH];
    avh_zero_bytes(p, sizeof p);
    if (lnk.dirty) {
        for (unsigned i = 0; i < LINK_STATE_BYTES; ++i) p[i + 5] = lnk.state[i];
        if (linux_link_send(now, p, DIAG_STATE)) lnk.dirty = 0;
    } else if (lnk.count) {
        p[5] = lnk.events[lnk.head].tag;
        p[6] = lnk.events[lnk.head].a;
        p[7] = lnk.events[lnk.head].b;
        vol_put(p + 8, lnk.events[lnk.head].value);
        p[12] = lnk.seq;
        if (!linux_link_send(now, p, DIAG_EVENT)) return;
        ++lnk.seq;
        lnk.head = (uint8_t)((lnk.head + 1) % LINK_EVENTS);
        --lnk.count;
    }
}

static void linux_link_poll(uint32_t now) {
    if (word(0xa01b991cu) < DIAG_MIN_LINUX) {
        store(&lnk.mailbox, 0);
        lnk.report = 0;
        return;
    }
    uint32_t reply = load(&lnk.mailbox);
    if ((reply & 0x80000000u) && now - lnk.query_ms < LINK_QUERY_MS) {
        store(&lnk.mailbox, 0);
        if (!lnk.report) lnk.dirty = 1;
        lnk.report = reply;
        lnk.answered = now;
    }
    if (now - lnk.answered >= LINK_EXPIRE_MS) lnk.report = 0;
    if (now - lnk.sent_ms < LINK_GAP_MS) return;
    if (now - lnk.query_ms >= LINK_QUERY_MS) {
        uint8_t p[DIAG_LENGTH];
        store(&lnk.mailbox, 0);
        lnk.query_ms = now;
        if (!phone_volume_owner()) {
            lnk.report = 0;
            return;
        }
        avh_zero_bytes(p, sizeof p);
        if (++lnk.serial == 0x80000000u) lnk.serial = 1;
        vol_put(p + 5, lnk.serial);
        store(&lnk.mailbox, lnk.serial);
        if (!linux_link_send(now, p, DIAG_QUERY)) store(&lnk.mailbox, 0);
    } else if (lnk.report) {
        linux_link_record(now);
    }
}

static void linux_link_flush(uint32_t now) {
    if (word(0xa01b991cu) >= DIAG_MIN_LINUX && lnk.report &&
        now - lnk.answered < LINK_EXPIRE_MS)
        linux_link_record(now);
}

__attribute__((unused)) /* the VM display reads its own report */
static void linux_link_telemetry(struct avh_telemetry *t) {
    t->wifi_state = (uint8_t)lnk.report;
    t->wifi_configured = (uint8_t)(lnk.report >> 8);
    t->wifi_platform = (uint8_t)(lnk.report >> 16);
    t->wifi_error = (uint8_t)(lnk.report >> 24) & 0x7f;
}
