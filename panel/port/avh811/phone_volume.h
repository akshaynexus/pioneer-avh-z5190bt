/* Only included by Task 31's controller and the host contract test. */
#include "../../../linux-dap/avh_phone_volume.h"

/* CVJ2791-G 0x2013ec1c passes the reassembled message (payload starts at
 * +6). The ISC task must not touch UI state. A low byte of 0xff identifies
 * an outstanding request, impossible for a valid ticket or no reading. */
static struct {
    uint32_t mailbox, serial, sent, ticket, confirmed;
    uint8_t generation;
} pv;

#ifndef AVH_ISC_OTHER
#define AVH_ISC_OTHER(msg) ((void)(msg))
#endif
/* The controller shares this service slot with linux_link.h. */
/* Bluetooth cover chunks, bt_art.h. */
#ifndef AVH_ART_RECEIVE
#define AVH_ART_RECEIVE(p) 0
#endif
#ifndef AVH_LINK_RECEIVE
#define AVH_LINK_RECEIVE(p) 0
#endif

static void phone_volume_receive(const uint8_t *msg) {
    AVH_ISC_OTHER(msg); /* prefs.h shares this slot; magics differ. */
    if (AVH_ART_RECEIVE(msg)) return;
    if (!msg || vol_get(msg) != (0xd40000u | VOL_SERVICE) ||
        msg[4] != VOL_LENGTH || msg[5]) return;
    const uint8_t *p = msg+6;
    if (AVH_LINK_RECEIVE(p)) return;
    if (!vol_valid(p) || p[12] != VOL_REPLY) return;
    uint32_t seq = vol_get(p+4), ticket = vol_get(p+8);
    if ((seq & 255) != 255 || (ticket && !vol_ticket(ticket))) return;
    if (!ticket) ticket = 254; /* explicit no-level reply, distinct from empty mailbox */
    __atomic_compare_exchange_n(&pv.mailbox, &seq, ticket, 0, __ATOMIC_RELEASE, __ATOMIC_RELAXED);
}

#ifndef AVH_VOLUME_SLOT
/* Table initialized by 0x2013eb98. No stock registration of service 16 in
 * the pinned image. Never take another service's slot, including on restart. */
#define AVH_VOLUME_SLOT ((uint32_t *)(0xa00cc040u + 4u*VOL_SERVICE))
#endif
static int phone_volume_owner(void) {
    uint32_t ours = (uint32_t)(uintptr_t)phone_volume_receive;
    if (load(AVH_VOLUME_SLOT) == ours) return 1;
    uint32_t seen = 0;
    return __atomic_compare_exchange_n(AVH_VOLUME_SLOT, &seen, ours, 0,
                                       __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE) || seen == ours;
}

static int phone_volume_send(uint32_t now, uint8_t op, uint32_t ticket) {
    uint8_t p[VOL_LENGTH];
    uint32_t seq = (++pv.serial << 8) | 255;
    pv.sent = now;
    vol_pack(p, seq, ticket, op);
    store(&pv.mailbox, seq);
    if (stock_isc_send(0, 0xd4, sizeof p, p, 0)) {
        store(&pv.mailbox, 0);
        return 0;
    }
    return 1;
}

static int phone_volume_route(void) {
    return word(0xa01b991cu) >= 822 && stock_front_source() == AVH_SYS_BTAUDIO &&
           !stock_ext_mode() && !phone_busy() && state.bt_audio && state.bt_occupied &&
           stock_bt_connected() == 1 && stock_bt_active_slot() == state.bt_audio &&
           phone_volume_owner();
}

/* Called on the Home task. Sample only the mailbox between polls. A missing
 * Linux process, power cycle or changed pairing generation expires the UI. */
static void phone_volume_poll(uint32_t now, uint32_t front, uint32_t ext) {
    uint32_t before = pv.ticket;
    if (front != AVH_SYS_BTAUDIO || ext || !phone_volume_route()) {
        store(&pv.mailbox, 0);
        pv.ticket = pv.generation = 0;
    } else {
        int changed = pv.generation != state.bt_generation;
        if (changed) {
            pv.generation = state.bt_generation;
            pv.ticket = 0;
            store(&pv.mailbox, 0);
        }
        uint32_t ack = load(&pv.mailbox);
        if (ack && (ack & 255) != 255) {
            store(&pv.mailbox, 0);
            if (ack == 254) {
                pv.ticket = 0;
            } else if (now - pv.sent <= 500) {
                pv.ticket = ack;
                pv.confirmed = now;
            }
        }
        if (now - pv.confirmed >= 1200) pv.ticket = 0;
        if (changed || now - pv.sent >= (pv.ticket ? 350u : 500u))
            phone_volume_send(now, VOL_QUERY, 0);
    }
    if (before != pv.ticket) state.telemetry_ms = now - TELEMETRY_POLL_MS;
}

static int phone_volume_step(int32_t step, uint32_t expected) {
    uint32_t now = stock_tick();
    if ((step != 1 && step != -1) || !vol_ticket(expected) || expected != pv.ticket ||
        now - pv.confirmed >= 1200 || pv.generation != state.bt_generation ||
        !phone_volume_route() || !read_bt_devices(0)) return 0;
    pv.ticket = 0;
    state.telemetry_ms = now - TELEMETRY_POLL_MS;
    return phone_volume_send(now, step == 1 ? VOL_UP : VOL_DOWN, expected);
}
