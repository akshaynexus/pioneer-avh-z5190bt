/* Included by avh_avrcp_volume.h. Fetches the phone's AVRCP cover art
 * thumbnail through the stock stack and serves the latest one to the
 * controller. Stack callbacks only copy; nothing here blocks them on I/O.
 *
 * libbt_stack 1d0d9ddc: attributes arrive one per 0x8333 event, thumbnail
 * bytes in 0x8342 events whose buffer the stack frees on return. The stack
 * opens the cover art channel itself for phones that advertise it. */
#include "avh_art.h"

enum { AV_ATTRIBUTE = 0x8333, AV_THUMB = 0x8341, AV_THUMB_DATA = 0x8342,
       AV_THUMB_DONE = 0x8343, ART_ATTRIBUTE = 8, ART_HANDLE = 7,
       ART_TIMEOUT_S = 10 };

struct art_attribute { uint8_t id; uint32_t attribute; uint16_t charset, len; const uint8_t *data; };
struct art_chunk { uint8_t id; uint16_t len; const uint8_t *data; };
#ifdef __arm__
_Static_assert(sizeof(struct art_attribute) == 16 && offsetof(struct art_attribute, len) == 10 &&
               offsetof(struct art_attribute, data) == 12, "93e04");
_Static_assert(sizeof(struct art_chunk) == 8 && offsetof(struct art_chunk, data) == 4, "94444");
#endif

static int (*art_attributes)(uint8_t, uint8_t);
static int (*art_thumbnail)(uint8_t, uint8_t, const uint8_t *);
static uint8_t (*art_state)(uint8_t);
static int (*av_write)(int, int, const void *, int);
static pthread_mutex_t art_lock = PTHREAD_MUTEX_INITIALIZER;
static struct {
    bool valid, busy; /* valid: image belongs to the current track */
    uint8_t peer;
    uint16_t generation;
    uint32_t length, received;
    long started;
    char have[ART_HANDLE + 1], want[ART_HANDLE + 1], loading[ART_HANDLE + 1];
    uint8_t image[ART_MAX], incoming[ART_MAX];
} art;

static long art_seconds(void) {
    struct timespec ts = {0};
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (long)ts.tv_sec;
}

/* A reconnect invalidates the phone's handles. The generation keeps counting. */
static void art_reset(void) {
    pthread_mutex_lock(&art_lock);
    art.valid = art.busy = false;
    art.length = art.received = 0;
    art.have[0] = art.want[0] = art.loading[0] = 0;
    pthread_mutex_unlock(&art_lock);
}

/* A metadata request means the track may have changed. Returns whether to
 * ask for the handle too. */
static bool art_request(uint8_t mask) {
    if (mask != 0x7f) return false;
    pthread_mutex_lock(&art_lock);
    art.valid = false;
    art.want[0] = 0;
    pthread_mutex_unlock(&art_lock);
    if (!art_thumbnail || !art_state) return false;
    /* 95484 searches one AVRCP slot, index 0, whatever the phone's device id. */
    uint8_t state = art_state(0);
    return state >= 2 && state <= 6;
}

/* Lock held. The returned handle is sent after unlocking. */
static bool art_begin(char *handle) {
    if (!art.want[0] || (art.busy && art_seconds() - art.started < ART_TIMEOUT_S)) return false;
    memcpy(art.loading, art.want, sizeof art.loading);
    memcpy(handle, art.want, sizeof art.want);
    art.received = 0;
    art.busy = true;
    art.started = art_seconds();
    return true;
}

static void art_fetch(uint8_t id, const char *handle) {
    if (!art_thumbnail(id, ART_HANDLE, (const uint8_t *)handle)) return;
    pthread_mutex_lock(&art_lock);
    art.busy = false;
    pthread_mutex_unlock(&art_lock);
}

/* True when the event is ours and must not reach the daemon. */
static bool art_event(uint16_t event, const uint8_t *p) {
    char handle[ART_HANDLE + 1];
    bool fetch = false;
    uint8_t id = p[0];
    if (event == AV_ATTRIBUTE) {
        struct art_attribute a;
        memcpy(&a, p, sizeof a);
        if (a.attribute != ART_ATTRIBUTE) return false;
        if (a.len != ART_HANDLE || !a.data) return true;
        for (unsigned i = 0; i < ART_HANDLE; ++i)
            if (a.data[i] < '0' || a.data[i] > '9') return true;
        pthread_mutex_lock(&art_lock);
        art.peer = id;
        memcpy(art.want, a.data, ART_HANDLE);
        art.want[ART_HANDLE] = 0;
        if (art.length && !memcmp(art.want, art.have, sizeof art.want)) art.valid = true;
        else fetch = art_begin(handle);
        pthread_mutex_unlock(&art_lock);
        if (fetch) art_fetch(id, handle);
        return true;
    }
    if (event != AV_THUMB && event != AV_THUMB_DATA && event != AV_THUMB_DONE) return false;
    pthread_mutex_lock(&art_lock);
    if (art.busy && id == art.peer) {
        if (event == AV_THUMB) {
            if (word(p + 2)) art.busy = false; /* 7: art channel not open */
        } else if (event == AV_THUMB_DATA) {
            struct art_chunk c;
            memcpy(&c, p, sizeof c);
            if (c.data && art.received <= ART_MAX && c.len <= ART_MAX - art.received) {
                memcpy(art.incoming + art.received, c.data, c.len);
                art.received += c.len;
            } else {
                art.received = ART_MAX + 1; /* too large, drop at completion */
            }
        } else {
            art.busy = false;
            if (!word(p + 2) && art.received >= 4 && art.received <= ART_MAX &&
                art.incoming[0] == 0xff && art.incoming[1] == 0xd8) {
                memcpy(art.image, art.incoming, art.received);
                art.length = art.received;
                memcpy(art.have, art.loading, sizeof art.have);
                if (!++art.generation) ++art.generation;
                art.valid = !memcmp(art.want, art.have, sizeof art.want);
            }
            /* The track moved on while this one was loading. */
            if (memcmp(art.want, art.loading, sizeof art.want)) fetch = art_begin(handle);
        }
    }
    pthread_mutex_unlock(&art_lock);
    if (fetch) art_fetch(id, handle);
    return true;
}

static void art_frame(uint8_t *frame, uint32_t serial, unsigned index) {
    uint8_t *p = frame + 8;
    static const uint8_t head[8] = {0x5a,0xa5,VOL_SERVICE,0,0xd4,0,8 + ART_LENGTH,0};
    memcpy(frame, head, sizeof head);
    memset(p, 0, ART_LENGTH);
    vol_put(p, ART_MAGIC);
    vol_put(p + 4, serial);
    vol_put(p + 8, art.generation | art.length << 16);
    p[12] = (uint8_t)index;
    p[13] = (uint8_t)(index >> 8);
    if (index < art_chunks(art.length)) {
        uint32_t at = index * ART_DATA, n = art.length - at;
        memcpy(p + 16, art.image + at, n < ART_DATA ? n : ART_DATA);
    }
    uint16_t crc = art_crc(p);
    p[14] = (uint8_t)crc;
    p[15] = (uint8_t)(crc >> 8);
}

static void art_serve(uint32_t serial, uint32_t ticket) {
    uint8_t frames[ART_WINDOW][8 + ART_LENGTH];
    unsigned count = 0;
    pthread_mutex_lock(&art_lock);
    if (art.valid) {
        unsigned chunks = art_chunks(art.length), next = ticket & 0xffff;
        bool same = ticket >> 16 == art.generation;
        if (same && next >= chunks) {
            art_frame(frames[count++], serial, chunks);
        } else {
            for (unsigned i = same ? next : 0; i < chunks && count < ART_WINDOW; ++i)
                art_frame(frames[count++], serial, i);
        }
    }
    pthread_mutex_unlock(&art_lock);
    for (unsigned i = 0; i < count; ++i)
        if (av_write(0, 0, frames[i], 8 + ART_LENGTH) < 0) break; /* controller asks again */
}
