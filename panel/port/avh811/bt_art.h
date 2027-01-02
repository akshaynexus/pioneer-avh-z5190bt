/* Bluetooth cover art from Linux (linux-dap/avh_art.h). Included after
 * phone_volume.h, whose service-16 receiver hands frames here.
 *
 * The ISC task only copies frames into a window of mailboxes. The Home task
 * feeds them to the player in order, asks for the next window, and shows the
 * image once Linux has confirmed it belongs to the current track. */
#include "../../../linux-dap/avh_art.h"

/* First overlay that answers VOL_ART. */
#define BT_ART_MIN_LINUX 825u
#define BT_ART_SOON_MS 200u  /* in the first second of a track */
#define BT_ART_RETRY_MS 400u /* waiting for an image or a lost frame */
#define BT_ART_WAIT_MS 15000u /* then assume this track has none for a while */
#define BT_ART_IDLE_MS 1500u

static struct {
    uint32_t serial, counter, sent, since, session, item;
    uint16_t generation, total, next, window;
    uint8_t ready, shown;
    struct { uint32_t full; uint8_t frame[ART_LENGTH]; } box[ART_WINDOW];
} ba;

static uint32_t bt_art_half(const uint8_t *p) { return p[0] | (uint32_t)p[1] << 8; }

/* Returns nonzero for an art frame, whether or not it is wanted. */
static int bt_art_receive(const uint8_t *msg) {
    if (!msg || vol_get(msg) != (0xd40000u | VOL_SERVICE) ||
        msg[4] != ART_LENGTH || msg[5]) return 0;
    const uint8_t *p = msg+6;
    if (vol_get(p) != ART_MAGIC) return 0;
    uint32_t serial = load(&ba.serial);
    if (!serial || vol_get(p+4) != serial || art_crc(p) != bt_art_half(p+14)) return 1;
    uint32_t slot = bt_art_half(p+12) % ART_WINDOW;
    if (!load(&ba.box[slot].full)) {
        for (unsigned i = 0; i < ART_LENGTH; ++i) ba.box[slot].frame[i] = p[i];
        store(&ba.box[slot].full, 1);
    }
    return 1;
}

static void bt_art_request(uint32_t now) {
    uint8_t p[VOL_LENGTH];
    if (!phone_volume_owner()) return;
    ba.sent = now;
    ba.window = ba.next;
    store(&ba.serial, 0);
    for (unsigned i = 0; i < ART_WINDOW; ++i) store(&ba.box[i].full, 0);
    if (!++ba.counter) ++ba.counter;
    vol_pack(p, ba.counter, (uint32_t)ba.generation << 16 | ba.next, VOL_ART);
    store(&ba.serial, ba.counter);
    (void)stock_isc_send(0, 0xd4, sizeof p, p, 0);
}

static void bt_art_stop(void) {
    store(&ba.serial, 0);
    ba.session = ba.item = 0;
}

/* `apply` runs material_bt_art with ba's session, item, image and chunk index
 * on the drawing stack, and returns its result. */
static void bt_art_poll(uint32_t now, uint32_t session, uint32_t item,
                        int32_t (*apply)(uint32_t, const uint8_t *)) {
    if (word(0xa01b991cu) < BT_ART_MIN_LINUX) return;
    if (ba.session != session || ba.item != item) {
        ba.session = session;
        ba.item = item;
        ba.since = now;
        ba.ready = ba.shown = 0;
        bt_art_request(now);
        return;
    }
    for (unsigned n = 0; n < ART_WINDOW; ++n) {
        /* A different image restarts at chunk 0, in the first mailbox. */
        if (load(&ba.box[0].full)) {
            const uint8_t *p = ba.box[0].frame;
            uint32_t generation = bt_art_half(p+8);
            if (!bt_art_half(p+12) && generation != ba.generation) {
                ba.generation = (uint16_t)generation;
                ba.total = (uint16_t)bt_art_half(p+10);
                ba.next = ba.window = 0;
                ba.ready = ba.shown = 0;
            }
        }
        uint32_t slot = ba.next % ART_WINDOW;
        if (!load(&ba.box[slot].full)) break;
        const uint8_t *p = ba.box[slot].frame;
        if (bt_art_half(p+12) == ba.next && ba.generation &&
            bt_art_half(p+8) == ba.generation) {
            if (ba.next >= art_chunks(ba.total)) {
                ba.ready = 1; /* "still current" */
            } else {
                int32_t rc = apply(0, p+16);
                if (rc == MATERIAL_INVALID) { /* lost our copy: start over */
                    ba.generation = ba.total = ba.next = 0;
                    bt_art_request(now);
                    return;
                }
                if (rc < 0) return;
                if (++ba.next == art_chunks(ba.total)) ba.ready = 1;
            }
        }
        store(&ba.box[slot].full, 0);
    }
    if (ba.ready && !ba.shown && apply(1, 0) >= 0) ba.shown = 1;
    if (!ba.ready && ba.next - ba.window >= ART_WINDOW) bt_art_request(now);
    else if (now - ba.sent >= (ba.ready || now - ba.since >= BT_ART_WAIT_MS
                               ? BT_ART_IDLE_MS :
                               now - ba.since < 1000 && !ba.next ? BT_ART_SOON_MS : BT_ART_RETRY_MS))
        bt_art_request(now);
}
