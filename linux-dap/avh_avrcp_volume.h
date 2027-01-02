/* Included by avh_bt_spp.c. Stock CVJ2791-G AV callbacks must never wait on
 * sockets, call ISC, keep a borrowed payload or consume a stock event. */
#include "avh_volume_socket.h"

enum { AV = 3, AV_CAP = 0x8305, AV_REGISTER = 0x8307, AV_SET = 0x8311, AV_STOP = 0x831f,
       AV_VOLUME = 0x832c, AV_LOST = 0x8336, AV_START = 0x8338,
       AV_VOLUME_BIT = 1 << 12 };
static int (*av_register)(uint8_t, uint32_t, uint32_t, uint32_t);
static int (*av_set)(uint8_t, uint8_t);
static pthread_mutex_t av_lock = PTHREAD_MUTEX_INITIALIZER;
static struct {
    callback cb;
    bool listening, capable[256], active, pending;
    uint8_t peer, level[256]; /* zero = unknown, otherwise value + 1 */
    uint32_t revision;
} av;

#include "avh_avrcp_art.h"

static void av_changed(void) {
    if (!(++av.revision & 0xffffffu)) ++av.revision;
}
static void av_reset(void) {
    pthread_mutex_lock(&av_lock);
    av.active = av.pending = false;
    memset(av.level, 0, sizeof av.level);
    memset(av.capable, 0, sizeof av.capable);
    av_changed();
    pthread_mutex_unlock(&av_lock);
    art_reset();
}
static void av_event(uint16_t event, void *payload) {
    const uint8_t *p = payload;
    uint8_t id;
    /* Cover art replies are ours: Pioneer never asks for them. */
    if (p && art_event(event, p)) return;
    /* Includes the high-frequency stream-data indication. */
    if (!p || (event != AV_REGISTER && event != AV_CAP && event != AV_SET && event != AV_VOLUME &&
               event != AV_LOST && event != AV_START && event != AV_STOP))
        goto forward;
    id = p[0];
    if (id == 0xff) goto forward;
    pthread_mutex_lock(&av_lock);
    bool current_peer = av.active && av.peer == id;
    switch (event) {
    case AV_CAP: /* BtAvGetCapabilityCfm 0x939d8, event list only */
        if (p[4] == 3) {
            av.capable[id] = !word(p + 2) && (vol_get(p + 8) & AV_VOLUME_BIT);
            av.level[id] = 0;
            if (current_peer) { av.pending = false; av_changed(); }
        }
        break;
    case AV_REGISTER: /* A failed subscription invalidates even an interim report. */
        if (!word(p+2) && (vol_get(p+4) & AV_VOLUME_BIT)) break;
        av.level[id] = 0;
        if (current_peer) { av.pending = false; av_changed(); }
        break;
    case AV_LOST:
    case AV_STOP:
        if (event == AV_LOST) {
            av.capable[id] = false;
            art_reset();
        }
        if (event == AV_LOST || av.pending) av.level[id] = 0;
        if (current_peer) { av.active = av.pending = false; av_changed(); }
        break;
    case AV_START:
        if (!current_peer) {
            if (av.active) av.level[av.peer] = 0;
            av.active = true;
            av.peer = id;
            av.pending = false;
            av_changed();
        }
        break;
    case AV_SET: /* BtAvSetAbsoluteVolCfm 0x93ef4 */
        if (!current_peer || !av.pending) break;
        av.pending = false;
        av.level[id] = !word(p+2) && p[4] < 128 ? p[4]+1 : 0;
        av_changed();
        break;
    case AV_VOLUME: /* BtAvVolumeChangeNotiInd 0x947c0 */
        if (av.capable[id]) {
            av.level[id] = p[1] < 128 ? p[1]+1 : 0;
            if (current_peer) { av.pending = false; av_changed(); }
        }
        break;
    }
    pthread_mutex_unlock(&av_lock);
forward:
    av.cb(event, payload);
}

/* Request volume on the same registration as Pioneer's own notifications.
 * Do not activate unsupported events or replace any existing subscription. */
AVH_EXPORT int BtAvNotiRegisterReq(uint8_t id, uint32_t mask, uint32_t interval, uint32_t context) {
    if (!av_register) return 1;
    int saved = errno;
    pthread_mutex_lock(&av_lock);
    bool subscribe = av.listening && av.capable[id];
    pthread_mutex_unlock(&av_lock);
    if (mask && subscribe && access(AVH_SPP_BYPASS, F_OK) != 0) mask |= AV_VOLUME_BIT;
    errno = saved;
    return av_register(id, mask, interval, context);
}

static void av_request(const uint8_t *p) {
    if (!vol_request(p)) return;
    if (!access(AVH_SPP_BYPASS, F_OK)) { av_reset(); return; }
    if (p[12] == VOL_ART) {
        art_retry();
        art_serve(vol_get(p+4), vol_get(p+8));
        return;
    }
    uint8_t reply[24] = {0x5a,0xa5,VOL_SERVICE,0,0xd4,0,24,0};
    pthread_mutex_lock(&av_lock);
    uint8_t id = av.peer, level = av.level[id];
    uint32_t ticket = av.active && av.capable[id] && level && !av.pending ?
                      (av.revision << 8) | level : 0;
    bool adjust = ticket && vol_get(p+8) == ticket &&
                  ((p[12] == VOL_UP && level < 128) || (p[12] == VOL_DOWN && level > 1));
    if (adjust) {
        av.pending = true;
        av.level[id] = 0;
        av_changed();
        ticket = 0;
    }
    pthread_mutex_unlock(&av_lock);
    if (adjust) {
        /* About one 16-step phone detent. Only a fresh notification or
         * successful confirmation may populate the next ticket. */
        int target = level - 1 + (p[12] == VOL_UP ? 8 : -8);
        (void)av_set(id, target < 0 ? 0 : target > 127 ? 127 : target);
    }
    vol_pack(reply+8, vol_get(p+4), ticket, VOL_REPLY);
    (void)av_write(0, 0, reply, sizeof reply);
}

static void *av_server(void *arg) {
    int listener = (int)(intptr_t)arg;
    for (;;) {
        int fd = accept4(listener, NULL, NULL, O_CLOEXEC | O_NONBLOCK);
        if (fd < 0) {
            if (errno == EINTR) continue;
            break;
        }
        struct pollfd wait = {fd, POLLIN, 0};
        uint8_t p[VOL_LENGTH+1];
        if (volume_peer(fd) && poll(&wait, 1, 80) > 0 && (wait.revents & POLLIN) &&
            recv(fd, p, sizeof p, 0) == VOL_LENGTH)
            av_request(p);
        close(fd);
    }
    close(listener);
    pthread_mutex_lock(&av_lock);
    av.listening = false;
    pthread_mutex_unlock(&av_lock);
    return NULL;
}

static void av_start(void) {
    pthread_mutex_lock(&av_lock);
    if (!av.listening) {
        int fd = socket(AF_UNIX, SOCK_SEQPACKET | O_CLOEXEC, 0);
        if (fd >= 0) {
            pthread_t tid;
            struct timespec ts = {0};
            clock_gettime(CLOCK_MONOTONIC, &ts);
            av.revision = (uint32_t)ts.tv_nsec;
            av_changed();
            if (bind(fd, VOL_ADDR, sizeof volume_addr) || listen(fd, 2) ||
                pthread_create(&tid, NULL, av_server, (void *)(intptr_t)fd)) {
                close(fd);
            } else {
                av.listening = true;
                pthread_detach(tid);
            }
        }
    }
    pthread_mutex_unlock(&av_lock);
}
