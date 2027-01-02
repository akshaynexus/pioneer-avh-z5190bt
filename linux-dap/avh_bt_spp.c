/*
 * CVJ2791-G / Bluetooth build a405f1c28d67967859e0f5f45ca6f1b34efee187
 * libbt_stack.so 1d0d9ddc6007be85cf0148d4994ceb4940b3e63e (Thumb).
 * Only this daemon's GEN, CM, AV and SPP callbacks are wrapped. The daemon must
 * receive every stock event, but 0x1f23c increments its registration counter
 * even for an unrelated 0x8603. Never feed our own confirmations to it.
 */
#include "avh_dap_sys.h"

#if defined(__arm__) && !defined(AVH_DAP_USE_SYSROOT)
/* Linux EABI and NPTL in the extracted glibc 2.19 sysroot. */
typedef unsigned long pthread_t;
typedef union { int align; char bytes[24]; } pthread_mutex_t;
#define PTHREAD_MUTEX_INITIALIZER {0}
extern int pthread_mutex_lock(pthread_mutex_t *);
extern int pthread_mutex_unlock(pthread_mutex_t *);
extern int pthread_create(pthread_t *, const void *, void *(*)(void *), void *);
extern int pthread_detach(pthread_t);
extern unsigned long getauxval(unsigned long);
struct sockaddr;
struct sockaddr_un { unsigned short sun_family; char sun_path[108]; };
struct pollfd { int fd; short events, revents; };
extern int socket(int, int, int);
extern int connect(int, const struct sockaddr *, unsigned);
extern int shutdown(int, int);
extern long send(int, const void *, size_t, int);
extern long recv(int, void *, size_t, int);
extern int poll(struct pollfd *, unsigned long, int);
extern int eventfd(unsigned, int);
#define AF_UNIX 1
#define SOCK_STREAM 1
#define SOCK_CLOEXEC O_CLOEXEC
#define SOCK_NONBLOCK 04000
#define EFD_NONBLOCK SOCK_NONBLOCK
#define EFD_CLOEXEC SOCK_CLOEXEC
#define MSG_NOSIGNAL 0x4000
#define POLLIN 1
#define POLLERR 8
#define POLLHUP 16
#define POLLNVAL 32
#define SHUT_RDWR 2
#else
#include <pthread.h>
#include <poll.h>
#include <sys/auxv.h>
#include <sys/eventfd.h>
#include <sys/socket.h>
#include <sys/un.h>
#endif

#ifndef AVH_SPP_SOCKET
#define AVH_SPP_SOCKET "/var/run/avh-rcv/spp"
#endif
#ifndef AVH_SPP_BYPASS
#define AVH_SPP_BYPASS "/tmp/avh-bypass"
#endif
/* Registration precedes USB enumeration. Use the immutable overlay profile,
 * never a writable runtime flag, to decide which private UUIDs to request.
 * The receiver still checks the profile and authorization on every link. */
#ifndef AVH_SPP_PROFILES
#define AVH_SPP_PROFILES 2
#endif
_Static_assert(AVH_SPP_PROFILES >= 0 && AVH_SPP_PROFILES <= 3, "invalid SPP profile mask");

enum { GEN = 0, CM = 1, SPP = 6, INSTANCES = 6 };
enum { POWER_ON = 0x8001, POWER_OFF = 0x8002, LOCAL_ADDR = 0x8026,
       AUTHORISE = 0x8131, CONNECT = 0x8137, DISCONNECT = 0x8143,
       SENT = 0x8601, RECEIVE = 0x8602, ACTIVE = 0x8603, INACTIVE = 0x8604 };
typedef void (*callback)(uint16_t, void *);
static callback original[SPP + 1];
static int (*register_cb)(uint16_t, callback);
static int (*activate)(uint16_t, const uint8_t *, uint16_t, const char *,
                       uint16_t, const char *);
static int (*deactivate)(uint8_t);
static int (*disconnect_peer)(uint8_t);
static int (*transmit)(uint8_t, uint16_t, const void *);
static uint8_t (*security_flags)(const uint8_t *, uint8_t *);

struct service { uint8_t selector, uuid[16]; const char *name; };
static const struct service services[] = {
    {8, {0x4d,0xe1,0x7a,0x00,0x52,0xcb,0x11,0xe6,0xbd,0xf4,0x08,0x00,0x20,0x0c,0x9a,0x66}, "Android Auto Wireless"},
    {4, {0xec,0x88,0x43,0x48,0xcd,0x41,0x40,0xa2,0x97,0x27,0x57,0x5d,0x50,0xbf,0x1f,0xd3}, "CarPlay"},
    {3, {0x00,0x00,0x00,0x00,0xde,0xca,0xfa,0xde,0xde,0xca,0xde,0xaf,0xde,0xca,0xca,0xff}, "Wireless iAP"}
};
enum { N_SERVICES = sizeof services / sizeof services[0] };

/* Use memcpy for the stack's temporary records, including unaligned fields.
 * Pointer offsets below refer to ARM. Host mocks use native pointer alignment. */
struct active { uint8_t id; uint16_t status, len; const uint8_t *uuid; };
struct connected {
    uint8_t id; uint16_t status; uint8_t addr[6];
    const uint8_t *uuid; uint16_t len; uint32_t channel;
    uint16_t port_len; const char *port;
};
struct disconnected {
    uint8_t id; uint16_t status; uint8_t addr[6]; uint16_t len;
    const uint8_t *uuid; uint32_t channel;
};
struct received { uint8_t id; uint16_t len; const uint8_t *data; };
#ifdef __arm__
_Static_assert(sizeof(struct active) == 12 && offsetof(struct active, uuid) == 8, "46bb4");
_Static_assert(sizeof(struct connected) == 32 && offsetof(struct connected, uuid) == 12 &&
               offsetof(struct connected, channel) == 20, "751fc");
_Static_assert(sizeof(struct disconnected) == 20 && offsetof(struct disconnected, uuid) == 12, "75388");
_Static_assert(sizeof(struct received) == 8 && offsetof(struct received, data) == 4, "46b74");
#endif

struct server {
    const struct service *service;
    uint8_t authorising[6];
    bool connected, retiring;
};
struct session {
    int fd, wake;
    uint8_t id, peer[6];
    bool busy;
};
static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static struct session *current;
static struct {
    bool powered, ready, disabled, claimed[N_SERVICES];
    uint8_t local[6], stock_left, occupied, next;
    bool reserved[INSTANCES];
    const uint8_t *stock_next;
    const struct service *pending;
    struct server server[INSTANCES];
} bt;

static uint16_t word(const void *p) {
    uint16_t n;
    memcpy(&n, p, sizeof n);
    return n;
}

static bool valid(const uint8_t *p) {
    static const uint8_t zero[6], ones[6] = {255,255,255,255,255,255};
    return memcmp(p, zero, 6) && memcmp(p, ones, 6);
}

static bool trusted(const uint8_t *peer) {
    /* adbd0 reads dev+0x3d. b2a90: auth, b2c58/b2c76: encryption,
     * b3a28 and aeffa: link key known. The APS1 flags are a different mask. */
    uint8_t flags = 0;
    return security_flags(peer, &flags) == 1 && (flags & 0x16) == 0x16;
}

static bool matches(const struct service *s, uint16_t n, const uint8_t *uuid) {
    return s && n == 16 && uuid && !memcmp(s->uuid, uuid, 16);
}

/* 19df8 fills 18-byte records from the controller before power-on.
 * 171dc / 1f23c enumerate them serially after DeviceInfoCfm (8023).
 * Inspect the list only in the verified non-PIE executable. Never infer
 * that iAP2 is free from a search of the executable's literal strings. */
static void stock_services(void) {
#ifdef AVH_BT_TEST
    const uint8_t *list = dlsym(RTLD_NEXT, "mock_stock_services");
    if (!list) { bt.disabled = true; return; }
#else
    static const uint8_t build_id[] = {
        0xa4,0x05,0xf1,0xc2,0x8d,0x67,0x96,0x78,0x59,0xe0,
        0xf5,0xf4,0x5c,0xa6,0xf1,0xb3,0x4e,0xfe,0xe1,0x87
    };
    if (getauxval(3 /* AT_PHDR */) != 0x8034 ||
        (uintptr_t)original[GEN] != 0xd2b9 ||
        memcmp((const void *)0x8180, build_id, sizeof build_id)) {
        bt.disabled = true;
        return;
    }
    const uint8_t *list = (const uint8_t *)0x2e27a;
#endif
    bt.stock_next = list;
    bt.stock_left = list[18 * INSTANCES];
    if (bt.stock_left > INSTANCES) { bt.disabled = true; return; }
    for (unsigned i = 0; i < bt.stock_left; ++i, list += 18)
        for (unsigned j = 0; j < N_SERVICES; ++j)
            if (matches(&services[j], word(list), list + 2)) bt.claimed[j] = true;
}

/* All Req calls below only enqueue (75f5c) and copy their inputs. No
 * callback is called inline. Never call the daemon callback under lock. */
static void register_next(void) {
    if (!bt.ready || bt.disabled || bt.stock_left || bt.pending ||
        !original[CM] || !original[SPP]) return;
    /* SppQueryIdleInstance (dbc74) shares six entries with outbound SPP.
     * Leave at least one available for the stock client. */
    if (bt.occupied >= INSTANCES - 1) return;
    while (bt.next < N_SERVICES) {
        unsigned i = bt.next++;
        if (bt.claimed[i]) continue;
        const struct service *s = &services[i];
        if (!(AVH_SPP_PROFILES & (s->selector == 8 ? 2 : 1))) continue;
        /* 44c60 accepts (0,NULL). 45d92 and 46b0c then select callbacks
         * instead of opening a SPPCOM<n> PTY. */
        if (!activate(16, s->uuid, (uint16_t)strlen(s->name), s->name, 0, NULL)) {
            bt.pending = s;
            return;
        }
    }
}

static void signal_worker(struct session *s) {
    uint64_t one = 1;
    while (write(s->wake, &one, sizeof one) < 0 && errno == EINTR) {}
}

static void stop(bool request_disconnect) {
    struct session *s = current;
    if (!s) return;
    current = NULL;
    shutdown(s->fd, SHUT_RDWR);
    signal_worker(s);
    if (request_disconnect) disconnect_peer(s->id);
}

static void retire_idle(void) {
    for (unsigned i = 0; i < INSTANCES; ++i) {
        struct server *v = &bt.server[i];
        if (v->service && !v->retiring && !v->connected && !valid(v->authorising))
            v->retiring = !deactivate(i);
    }
}

static void bypass(void) {
    bt.disabled = true;
    stop(true);
    retire_idle();
}

static void dispose(struct session *s) {
    if (s->wake >= 0) close(s->wake);
    if (s->fd >= 0) close(s->fd);
    free(s);
}

/* One receiver session, one outstanding SPP send. This worker exclusively
 * closes its descriptors, so a late wake cannot write to a reused fd. */
static void *relay(void *arg) {
    struct session *s = arg;
    struct pollfd fds[] = {{s->fd, POLLIN, 0}, {s->wake, POLLIN, 0}};
    uint8_t buf[512];
    unsigned timeouts = 0;
    for (;;) {
        int n = poll(fds, 2, 100);
        if (n < 0 && errno == EINTR) continue;
        pthread_mutex_lock(&lock);
        if (current != s) { pthread_mutex_unlock(&lock); break; }
        if (access(AVH_SPP_BYPASS, F_OK) == 0) bypass();
        else if (n < 0 || (fds[0].revents & (POLLERR | POLLNVAL)) ||
                 !trusted(s->peer) || (!n && s->busy && ++timeouts >= 50)) {
            stop(true);
        } else {
            if (fds[1].revents & POLLIN) {
                uint64_t count;
                (void)read(s->wake, &count, sizeof count);
            }
            if (!s->busy && (fds[0].revents & POLLIN)) {
                long len = recv(s->fd, buf, sizeof buf, 0);
                if (len > 0) {
                    timeouts = 0;
                    s->busy = true;
                    if (transmit(s->id, (uint16_t)len, buf)) stop(true);
                } else if (!len || (errno != EINTR && errno != EAGAIN)) stop(true);
            } else if (fds[0].revents & POLLHUP) stop(true);
            fds[0].events = s->busy ? 0 : POLLIN;
        }
        bool done = current != s;
        pthread_mutex_unlock(&lock);
        if (done) break;
    }
    dispose(s);
    return NULL;
}

/* The stack frees the receive buffer at 45dc0. A short/nonblocking write
 * must terminate the stream rather than drop bytes or stall the BT task. */
static bool deliver(int fd, const void *p, size_t len) {
    long n;
    do { n = send(fd, p, len, MSG_NOSIGNAL); } while (n < 0 && errno == EINTR);
    return n == (long)len;
}

static bool start(const struct connected *c, const struct service *service) {
    static const struct sockaddr_un address = {AF_UNIX, AVH_SPP_SOCKET};
    uint8_t header[18] = {'A','P','S','1', service->selector, 7};
    if (current || bt.disabled || !bt.ready || c->port_len || c->port ||
        !valid(c->addr) || !memcmp(c->addr, bt.local, 6) || !trusted(c->addr)) return false;
    /* a8826 reverses HCI order. cb2bc/cb2d8 and cb22c preserve the
     * resulting MSB-first address for both the application and BTM. */
    memcpy(header + 6, bt.local, 6);
    memcpy(header + 12, c->addr, 6);
    struct session *s = calloc(1, sizeof *s);
    if (!s) return false;
    s->id = c->id;
    memcpy(s->peer, c->addr, 6);
    s->wake = eventfd(0, EFD_NONBLOCK | EFD_CLOEXEC);
    s->fd = socket(AF_UNIX, SOCK_STREAM | SOCK_NONBLOCK | SOCK_CLOEXEC, 0);
    pthread_t tid;
    if (s->wake < 0 || s->fd < 0 ||
        connect(s->fd, (const struct sockaddr *)&address, sizeof address) ||
        !deliver(s->fd, header, sizeof header) || pthread_create(&tid, NULL, relay, s)) {
        dispose(s);
        return false;
    }
    current = s;
    pthread_detach(tid);
    return true;
}

static bool activation(const void *param) {
    struct active a;
    memcpy(&a, param, sizeof a);
    bool ours = matches(bt.pending, a.len, a.uuid);
    if (!a.status && a.id < INSTANCES && !bt.reserved[a.id]) {
        ++bt.occupied;
        bt.reserved[a.id] = true;
        if (ours) bt.server[a.id].service = bt.pending;
    }
    if (ours) {
        bt.pending = NULL;
    } else {
        /* A duplicate or out-of-order confirmation cannot finish the
         * daemon's list early, or transfer a stock handle to this hook. */
        for (unsigned i = 0; i < N_SERVICES; ++i)
            if (matches(&services[i], a.len, a.uuid)) bt.claimed[i] = true;
        if (bt.stock_left && a.len == word(bt.stock_next) && a.len <= 16 &&
            a.uuid && !memcmp(a.uuid, bt.stock_next + 2, a.len)) {
            --bt.stock_left;
            bt.stock_next += 18;
        }
    }
    register_next();
    return ours;
}

/* Return true only for private events. 8131 is always forwarded: bluetooth
 * 16624 checks its device table at c3ac and 186c0 tail-calls the one real
 * BtCmSppAuthoriseRes. Successful 8137 must match that indication too. */
static bool handle(uint16_t event, const uint8_t *p) {
    if (event == POWER_OFF || (event == POWER_ON && !bt.powered)) {
        stop(false);
        memset(&bt, 0, sizeof bt);
        bt.powered = event == POWER_ON && p && !word(p);
        return false;
    }
    if (!p || !bt.powered) return false;
    if (event == LOCAL_ADDR && !bt.ready && !word(p) && valid(p + 2)) {
        memcpy(bt.local, p + 2, 6);
        bt.ready = true;
        stock_services();
        register_next();
        return false;
    }
    if (event == ACTIVE) return activation(p);
    if (event != CONNECT && event != DISCONNECT && event != AUTHORISE &&
        event != SENT && event != RECEIVE && event != INACTIVE) return false;
    uint8_t id = event == AUTHORISE ? p[6] : event == SENT ? p[2] : p[0];
    if (id >= INSTANCES || !bt.server[id].service) return false;
    struct server *v = &bt.server[id];
    struct session *s = current && current->id == id ? current : NULL;
    switch (event) {
    case AUTHORISE:
        memcpy(v->authorising, p, 6);
        return false;
    case CONNECT: {
        struct connected c;
        memcpy(&c, p, sizeof c);
        if (!matches(v->service, c.len, c.uuid)) return false;
        bool expected = !memcmp(v->authorising, c.addr, 6);
        memset(v->authorising, 0, 6);
        if (!c.status && !v->connected) {
            v->connected = true;
            if (!expected || !start(&c, v->service)) disconnect_peer(id);
        }
        break;
    }
    case DISCONNECT: {
        struct disconnected d;
        memcpy(&d, p, sizeof d);
        if (!matches(v->service, d.len, d.uuid)) return false;
        if (s && memcmp(d.addr, s->peer, 6)) return false;
        if (s) stop(false);
        v->connected = false;
        memset(v->authorising, 0, 6);
        break;
    }
    case SENT:
        if (s && s->busy) {
            if (word(p)) stop(true);
            else { s->busy = false; signal_worker(s); }
        }
        break;
    case RECEIVE:
        if (s) {
            struct received r;
            memcpy(&r, p, sizeof r);
            if (r.len && (bt.disabled || !r.data || !trusted(s->peer) ||
                          !deliver(s->fd, r.data, r.len)))
                stop(true);
        }
        break;
    case INACTIVE:
        if (!word(p + 2)) {
            if (s) stop(false);
            memset(v, 0, sizeof *v);
        }
        break;
    }
    return true;
}

#include "avh_avrcp_volume.h"

static void dispatch(unsigned slot, uint16_t event, void *p) {
    /* BtCmServiceDisconInd, 0x752c4. The AV-specific disconnect event
     * alone is insufficient on 8.11. Drop all cached levels on AV loss. */
    if (slot == CM && event == 0x8140 && p && word((uint8_t *)p + 10) == 4) av_reset();
    if (slot == GEN && (event == POWER_OFF || event == POWER_ON)) av_reset();
    int saved = errno;
    pthread_mutex_lock(&lock);
    bool off = access(AVH_SPP_BYPASS, F_OK) == 0;
    if (off) bt.disabled = true;
    bool private_event = AVH_SPP_PROFILES && handle(event, p);
    if (off) bypass();
    callback cb = original[slot];
    pthread_mutex_unlock(&lock);
    errno = saved;
    if (!private_event && cb) cb(event, p);
}
static void gen(uint16_t e, void *p) { dispatch(GEN, e, p); }
static void cm(uint16_t e, void *p) { dispatch(CM, e, p); }
static void spp(uint16_t e, void *p) { dispatch(SPP, e, p); }

__attribute__((constructor)) static void resolve(void) {
    avh_strip_ld_preload("libavh_bt_spp.so");
    register_cb = dlsym(RTLD_NEXT, "BtAppRegisterBthandlecbReq");
    av_register = dlsym(RTLD_NEXT, "BtAvNotiRegisterReq");
    av_set = dlsym(RTLD_NEXT, "BtAvSetAbsoluteVolReq");
    av_write = dlsym(RTLD_DEFAULT, "ISC_write");
    art_attributes = dlsym(RTLD_NEXT, "BtAvGetElementAttributesReq");
    art_thumbnail = dlsym(RTLD_NEXT, "BtAvGetLinkedThumbnailReq");
    art_state = dlsym(RTLD_NEXT, "btGetCoverArtState");
    activate = dlsym(RTLD_NEXT, "BtSppActiveServerReq");
    deactivate = dlsym(RTLD_NEXT, "BtSppDeactiveServerReq");
    disconnect_peer = dlsym(RTLD_NEXT, "BtCmSppExtendUuidDisconReq");
    transmit = dlsym(RTLD_NEXT, "BtSppDataSendReq");
    security_flags = dlsym(RTLD_NEXT, "BTM_GetSecurityFlags");
}

/* The daemon asks for attributes 1-7. Add 8, the cover art handle, only for
 * a phone whose service record made the stack open the art channel. */
AVH_EXPORT int BtAvGetElementAttributesReq(uint8_t id, uint8_t mask) {
    if (!art_attributes) return 1;
    int saved = errno;
    if (av.cb && art_request(id, mask) && access(AVH_SPP_BYPASS, F_OK)) mask |= 0x80;
    errno = saved;
    return art_attributes(id, mask);
}

AVH_EXPORT int BtAppRegisterBthandlecbReq(uint16_t slot, callback cb) {
    if (!register_cb) return 1;
    /* Only the AV observer and disconnect resets are needed without SPP. */
    if (!AVH_SPP_PROFILES && slot == SPP) return register_cb(slot, cb);
    if (slot == AV && cb && av_register && av_set && av_write && access(AVH_SPP_BYPASS, F_OK)) {
        if (av.cb) return register_cb(slot, cb);
        av.cb = cb;
        int rc = register_cb(slot, av_event);
        if (!rc) av_start();
        else av.cb = NULL;
        return rc;
    }
    callback wrapper = slot == GEN ? gen : slot == CM ? cm : slot == SPP ? spp : NULL;
    if (!wrapper || !cb || !activate || !deactivate || !disconnect_peer || !transmit ||
        !security_flags || access(AVH_SPP_BYPASS, F_OK) == 0) return register_cb(slot, cb);
    pthread_mutex_lock(&lock);
    int result = register_cb(slot, wrapper);
    if (!result) {
        original[slot] = cb;
        /* LOCAL_ADDR can precede the last callback registration. */
        register_next();
    }
    pthread_mutex_unlock(&lock);
    return result;
}
