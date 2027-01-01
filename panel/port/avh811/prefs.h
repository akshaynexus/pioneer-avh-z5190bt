/* Only included by Task 31's controller and the ARM contract test.
 *
 * Material's own preferences, kept under /data by the optional Linux overlay.
 * Stock Linux has no such service: nothing is sent and Material stays
 * session-only. No stock setting key or backup byte is read or written.
 * Wire format: linux-dap/avh_prefs_protocol.h.
 *
 * The includer provides state.started, load, store, word and stock_isc_send. */
#include "../../../linux-dap/avh_prefs_protocol.h"

extern int32_t material_native_prefs(uint8_t *out, size_t len);
extern int32_t material_native_prefs_restore(const uint8_t *record, size_t len, uint32_t kept);
static int phone_volume_owner(void); /* phone_volume.h shares service 16 */

enum {
    PREFS_QUIET_MS = 2000,   /* save after this long without another change */
    PREFS_SPACING_MS = 5000, /* and no sooner than this after the last save */
    PREFS_TIMEOUT_MS = 5000
};
enum { PREFS_IDLE, PREFS_WAITING, PREFS_WRITING, PREFS_REPLIED };

static struct {
    /* phase << 24 | status << 16 | reply op << 8 | sequence */
    uint32_t mailbox;
    uint32_t since, wait;           /* last request or answer, and the gap owed after it */
    uint32_t changed;               /* when the record last moved */
    uint32_t seen, stored, sending; /* record checksums */
    uint8_t seq, failures, loaded, off, matched, have, restore, kept, shown;
    _Alignas(4) uint8_t current[PREFS_RECORD];
    _Alignas(4) uint8_t record[PREFS_RECORD]; /* the one successful load */
} pf;

/* ISC task. Touches only the mailbox and, while it owns it, pf.record. */
static void prefs_receive(const uint8_t *msg) {
    if (!msg || vol_get(msg) != (0xd40000u | PREFS_SERVICE) || msg[5] ||
        msg[4] < PREFS_SHORT) return;
    const uint8_t *p = msg + 6;
    if (!prefs_magic(p)) return;
    uint32_t op = p[4], status = p[7];
    int carries = op == (PREFS_LOAD | PREFS_ACK) && status == PREFS_OK;
    if (status > PREFS_IO || p[6] != (carries ? PREFS_RECORD : 0) ||
        msg[4] != (carries ? PREFS_LONG : PREFS_SHORT) ||
        (carries && !prefs_record_valid(p + PREFS_HEADER))) return;
    uint32_t expect = (uint32_t)PREFS_WAITING << 24 | op << 8 | p[5];
    if (!__atomic_compare_exchange_n(&pf.mailbox, &expect, (uint32_t)PREFS_WRITING << 24, 0,
                                     __ATOMIC_ACQUIRE, __ATOMIC_RELAXED)) return;
    if (carries)
        for (unsigned i = 0; i < PREFS_RECORD; ++i) pf.record[i] = p[PREFS_HEADER + i];
    store(&pf.mailbox, (uint32_t)PREFS_REPLIED << 24 | status << 16 | op << 8);
}
#define AVH_ISC_OTHER(msg) prefs_receive(msg)

static int prefs_supported(void) {
    uint32_t version = word(0xa01b991cu);
    return version >= PREFS_LINUX_VERSION && version <= 9999;
}

/* Private stack, Material started. */
static void prefs_capture(void) {
    if (prefs_supported() && !material_native_prefs(pf.current, PREFS_RECORD))
        pf.have = 1;
}
static int prefs_unapplied(void) { return pf.restore || pf.kept != pf.shown; }
static int32_t prefs_apply(void) {
    if (!prefs_unapplied()) return 0;
    int32_t flags = material_native_prefs_restore(
        pf.restore ? pf.record : 0, pf.restore ? PREFS_RECORD : 0, pf.kept);
    if (flags < 0) return 0;
    pf.restore = 0;
    pf.shown = pf.kept;
    prefs_capture();
    return flags;
}

/* No usable answer. Stop claiming persistence and retry ever more slowly. */
static void prefs_failed(uint32_t now) {
    pf.since = now;
    pf.kept = 0;
    if (pf.failures < 6) ++pf.failures;
    pf.wait = 1000u << pf.failures;
}
static void prefs_reply(uint32_t now, uint32_t box) {
    uint32_t op = (box >> 8) & 255, status = (box >> 16) & 255;
    pf.since = now;
    if (status == PREFS_VOLATILE) {
        pf.off = 1;
        pf.kept = 0;
    } else if (op == (PREFS_LOAD | PREFS_ACK)) {
        if (status > PREFS_CORRUPT) {
            prefs_failed(now);
            return;
        }
        pf.loaded = 1;
        pf.failures = 0;
        pf.wait = 0;
        /* An empty or damaged store is written once. Nothing is claimed
         * until that write succeeds. */
        if (status == PREFS_OK) {
            pf.stored = prefs_stored_crc(pf.record);
            pf.matched = pf.restore = pf.kept = 1;
        }
    } else if (status == PREFS_OK) {
        pf.stored = pf.sending;
        pf.matched = pf.kept = 1;
        pf.failures = 0;
        pf.wait = PREFS_SPACING_MS;
    } else {
        prefs_failed(now);
    }
}

__attribute__((noinline))
static void prefs_send(uint32_t now, uint32_t op) {
    _Alignas(4) uint8_t p[PREFS_LONG];
    unsigned save = op == PREFS_SAVE, length = save ? PREFS_LONG : PREFS_SHORT;
    for (unsigned i = PREFS_HEADER; i < length; ++i)
        p[i] = save ? pf.current[i - PREFS_HEADER] : 0;
    prefs_header(p, op, ++pf.seq, save ? PREFS_RECORD : 0, 0);
    pf.since = now;
    pf.sending = prefs_stored_crc(pf.current);
    store(&pf.mailbox, (uint32_t)PREFS_WAITING << 24 | (op | PREFS_ACK) << 8 | pf.seq);
    if (stock_isc_send(0, 0xd4, length, p, 0)) {
        store(&pf.mailbox, 0);
        prefs_failed(now);
    }
}

/* Task 31, outside avh_call(). One request at a time. */
static void prefs_poll(uint32_t now) {
    if (pf.off || !prefs_supported()) return;
    if (pf.have && pf.seen != prefs_stored_crc(pf.current)) {
        pf.seen = prefs_stored_crc(pf.current);
        pf.changed = now;
    }
    uint32_t box = load(&pf.mailbox), phase = box >> 24;
    if (phase == PREFS_REPLIED) {
        store(&pf.mailbox, 0);
        prefs_reply(now, box);
    } else if (phase == PREFS_WAITING) {
        if (now - pf.since >= PREFS_TIMEOUT_MS &&
            __atomic_compare_exchange_n(&pf.mailbox, &box, 0, 0,
                                        __ATOMIC_ACQ_REL, __ATOMIC_RELAXED))
            prefs_failed(now);
        return;
    } else if (phase == PREFS_WRITING) {
        return;
    }
    if (pf.off || now - pf.since < pf.wait || !phone_volume_owner()) return;
    if (!pf.loaded)
        prefs_send(now, PREFS_LOAD);
    else if (!pf.restore && pf.have && (!pf.matched || pf.seen != pf.stored) &&
             now - pf.changed >= PREFS_QUIET_MS)
        prefs_send(now, PREFS_SAVE);
}
