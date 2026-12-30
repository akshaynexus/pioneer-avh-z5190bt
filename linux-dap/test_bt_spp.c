/* Run from a private build directory with LD_PRELOAD=./libavh_bt_spp.so.
 * AVH_REAL_STACK exercises Pioneer's actual Thumb event constructors without
 * powering the radio. Mock builds use -DAVH_BT_TEST on the interposer and
 * -DAVH_SPP_SOCKET='"./spp"' -DAVH_SPP_BYPASS='"./bypass"' on both targets. */
#include "avh_dap_sys.h"
#define CHECK(expr) do { if (!(expr)) { fprintf(stderr, "FAIL %d %s\n", __LINE__, #expr); _exit(1); } } while (0)
typedef void (*callback)(uint16_t, void *);
extern int BtAppRegisterBthandlecbReq(uint16_t, callback);
#ifdef AVH_DAEMON_LOAD
/* Load this test DSO before the production preload in the extracted daemon.
 * Its dependencies and the interposer initialize first. Exit before main
 * can open hardware, start tasks or read device settings. */
extern unsigned long getauxval(unsigned long);
__attribute__((constructor)) static void daemon_load(void) {
    static const uint8_t build_id[] = {
        0xa4,0x05,0xf1,0xc2,0x8d,0x67,0x96,0x78,0x59,0xe0,
        0xf5,0xf4,0x5c,0xa6,0xf1,0xb3,0x4e,0xfe,0xe1,0x87
    };
    CHECK(getauxval(3) == 0x8034);
    CHECK(!memcmp((const void *)0x8180, build_id, sizeof build_id));
    CHECK(*(volatile uint8_t *)0x2e2e6 == 0);
    void *library = dlopen("libavh_bt_spp.so", RTLD_NOW | RTLD_NOLOAD);
    CHECK(library);
    /* RTLD_DEFAULT returns the executable's canonical PLT address.
     * Call that stub, then check its resolved R_ARM_JUMP_SLOT. */
    int (*reg)(uint16_t, callback) = dlsym(RTLD_DEFAULT, "BtAppRegisterBthandlecbReq");
    CHECK((uintptr_t)reg == 0xa8e0);
    callback daemon = (callback)0xd2b9;
    CHECK(!reg(0, daemon));
    CHECK(*(void *volatile *)0x2d768 == dlsym(library, "BtAppRegisterBthandlecbReq"));
    CHECK(!reg(1, daemon));
    CHECK(!reg(6, daemon));
    CHECK(reg(6, daemon) == 1);
    fprintf(stderr, "PASS daemon build ID, load addresses, registration via preload and vendor stack before main\n");
    _exit(0);
}
#else
static unsigned forwarded;
static uint16_t last;
static void *arg;
static void stock(uint16_t e, void *p) { ++forwarded; last = e; arg = p; }

#ifdef AVH_REAL_STACK
typedef struct { uint8_t bytes[6]; } addr_t;
extern void BtGenPowerOnCfm(uint16_t, uint16_t, void *);
extern void BtGenReadLocalAddrCfm(uint16_t, addr_t);
extern void BtSppActiveServerCfm(uint8_t, uint16_t, uint16_t, const void *);
extern void BtCmSppAuthoriseInd(addr_t, uint8_t);
extern void BtCmSppExtendUuidConInd(uint8_t, uint16_t, addr_t, const void *,
                                     uint16_t, uint32_t, uint16_t, const void *);
extern void BtCmSppExtendUuidDisconInd(uint8_t, uint16_t, addr_t, uint16_t,
                                        const void *, uint32_t);
extern void BtSppDataReceiveInd(uint8_t, uint16_t, const void *);
extern void BtSppDataSendCfm(uint16_t, uint8_t);
extern int BtSppActiveServerReq(uint16_t, const void *, uint16_t, const char *, uint16_t, const char *);
extern int app_spp_checkportname(uint16_t, const char *);
extern uint8_t BTM_GetSecurityFlags(const uint8_t *, uint8_t *);
static const addr_t addr = {{0x20,1,2,3,4,5}};
static const uint8_t uuid[16] = {1,2,3,4,5,6,7,8,9};
static void inspect(uint16_t event, void *p) {
    uint8_t *v = p;
    stock(event, p);
    uintptr_t ptr;
    CHECK(v);
    switch (event) {
    case 0x8001: CHECK(!v[0] && v[2] == 0x80 && v[3] == 0xb0); break;
    case 0x8026: CHECK(!memcmp(v + 2, &addr, 6)); break;
    case 0x8131: CHECK(!memcmp(v, &addr, 6) && v[6] == 4); break;
    case 0x8137:
        CHECK(v[0] == 4 && v[2] == 0 && !memcmp(v + 4, &addr, 6) &&
              v[16] == 16 && v[20] == 9 && !v[24]);
        memcpy(&ptr, v + 12, 4);
        CHECK(ptr == (uintptr_t)uuid);
        break;
    case 0x8143:
        CHECK(v[0] == 4 && v[2] == 2 && !memcmp(v + 4, &addr, 6) &&
              v[10] == 16 && v[16] == 9);
        memcpy(&ptr, v + 12, 4);
        CHECK(ptr == (uintptr_t)uuid);
        break;
    case 0x8603:
        CHECK(v[0] == 4 && v[2] == 0 && v[4] == 16);
        memcpy(&ptr, v + 8, 4);
        CHECK(ptr == (uintptr_t)uuid);
        break;
    case 0x8602:
        CHECK(v[0] == 4 && v[2] == 5);
        memcpy(&ptr, v + 4, 4);
        CHECK(ptr == (uintptr_t)uuid);
        break;
    case 0x8601: CHECK(v[0] == 3 && v[2] == 4); break;
    default: CHECK(0);
    }
}
int main(void) {
    CHECK(!BtAppRegisterBthandlecbReq(0, inspect));
    CHECK(!BtAppRegisterBthandlecbReq(1, inspect));
    CHECK(!BtAppRegisterBthandlecbReq(6, inspect));
    CHECK(BtAppRegisterBthandlecbReq(6, stock) == 1);
    CHECK(app_spp_checkportname(0, NULL) == 1);
    CHECK(app_spp_checkportname(6, "SPPCOM") == 1);
    CHECK(app_spp_checkportname(6, "badcom") == 0);
    CHECK(BtSppActiveServerReq(16, uuid, 4, "test", 0, NULL) == 1);
    uint8_t f = 0;
    CHECK(!BTM_GetSecurityFlags(addr.bytes, &f));
    BtGenPowerOnCfm(0, 0xb080, NULL);
    BtGenReadLocalAddrCfm(0, addr);
    BtSppActiveServerCfm(4, 0, 16, uuid);
    BtCmSppAuthoriseInd(addr, 4);
    BtCmSppExtendUuidConInd(4, 0, addr, uuid, 16, 9, 0, NULL);
    BtSppDataReceiveInd(4, 5, uuid);
    BtSppDataSendCfm(3, 4);
    BtCmSppExtendUuidDisconInd(4, 2, addr, 16, uuid, 9);
    CHECK(forwarded == 8);
    printf("PASS real Pioneer registration, security miss, port validation and eight callback layouts\n");
    return 0;
}
#else
#if defined(__arm__) && !defined(AVH_DAP_USE_SYSROOT)
struct sockaddr;
struct sockaddr_un { unsigned short sun_family; char sun_path[108]; };
struct pollfd { int fd; short events, revents; };
extern int socket(int, int, int);
extern int bind(int, const struct sockaddr *, unsigned);
extern int listen(int, int);
extern int accept(int, struct sockaddr *, unsigned *);
extern int poll(struct pollfd *, unsigned long, int);
extern int usleep(unsigned);
#define AF_UNIX 1
#define SOCK_STREAM 1
#define POLLIN 1
#else
#include <poll.h>
#include <sys/socket.h>
#include <sys/un.h>
#endif
#ifndef AVH_SPP_SOCKET
#define AVH_SPP_SOCKET "./spp"
#endif
#ifndef AVH_SPP_BYPASS
#define AVH_SPP_BYPASS "./bypass"
#endif

extern callback mock_callback(unsigned);
extern uint8_t mock_stock_services[109], requested[3][16], outgoing[1024], sent_id;
extern uint16_t sent_size;
extern int requests, rejected, retired;
extern _Atomic int sent, disconnected, flags;
static const uint8_t ids[][16] = {
    {0x4d,0xe1,0x7a,0,0x52,0xcb,0x11,0xe6,0xbd,0xf4,8,0,0x20,0x0c,0x9a,0x66},
    {0xec,0x88,0x43,0x48,0xcd,0x41,0x40,0xa2,0x97,0x27,0x57,0x5d,0x50,0xbf,0x1f,0xd3},
    {0,0,0,0,0xde,0xca,0xfa,0xde,0xde,0xca,0xde,0xaf,0xde,0xca,0xca,0xff},
    {0,0,0,0,0xde,0xca,0xfa,0xde,0xde,0xca,0xde,0xaf,0xde,0xca,0xca,0xfe}
};
static const uint8_t power[8] = {0,0,0x80,0xb0}, local[8] = {0,0,0x10,5,4,3,2,1};
static const uint8_t peer[6] = {0x20,1,2,3,4,5};

static void event(int slot, uint16_t e, const void *p, unsigned pass) {
    unsigned n = forwarded;
    mock_callback(slot)(e, (void *)p);
    CHECK(forwarded == n + pass && (!pass || (last == e && arg == p)));
}
static void confirm(uint8_t id, int i, unsigned pass, uint16_t status) {
    struct { uint8_t id; uint16_t status, len; const uint8_t *uuid; } a = {id,status,16,ids[i]};
    event(6, 0x8603, &a, pass);
}
static void incoming(uint8_t id, int i, int auth, unsigned pass) {
    uint8_t a[] = {0x20,1,2,3,4,5,id};
    if (auth) event(1, 0x8131, a, 1);
    struct {
        uint8_t id; uint16_t status; uint8_t addr[6]; const uint8_t *uuid;
        uint16_t len; uint32_t scn; uint16_t port_len; const char *port;
    } c = {id,0,{0},ids[i],16,12,0,NULL};
    memcpy(c.addr, peer, 6);
    event(1, 0x8137, &c, pass);
}
static void lost(uint8_t id, int i, unsigned pass) {
    struct { uint8_t id; uint16_t status; uint8_t addr[6]; uint16_t len;
             const uint8_t *uuid; uint32_t scn; } d = {id,2,{0},16,ids[i],12};
    memcpy(d.addr, peer, 6);
    event(1, 0x8143, &d, pass);
}
static void data(uint8_t id, unsigned pass) {
    struct { uint8_t id; uint16_t len; const void *data; } r = {id,6,peer};
    event(6, 0x8602, &r, pass);
}
static void ack(uint8_t id, uint8_t status, unsigned pass) {
    uint8_t a[] = {status,0,id,0};
    event(6, 0x8601, a, pass);
}

static int readable(int fd, int ms) {
    struct pollfd p = {fd,POLLIN,0};
    return poll(&p, 1, ms);
}
static void expect(int fd, const uint8_t *bytes, unsigned len) {
    uint8_t buf[32];
    CHECK(len <= sizeof buf);
    do {
        CHECK(readable(fd, 1500) == 1);
        long n = read(fd, buf, len);
        CHECK(n > 0 && !memcmp(bytes, buf, n));
        bytes += n;
        len -= n;
    } while (len);
}
static void eof(int fd) {
    char byte;
    CHECK(readable(fd, 1500) == 1 && read(fd, &byte, 1) == 0);
    close(fd);
}
static void wait_for(_Atomic int *p, int n) {
    for (int i = 0; i < 1500 && atomic_load(p) != n; ++i) usleep(1000);
    CHECK(atomic_load(p) == n);
}
static int session(int listener, uint8_t id, int i, uint8_t selector) {
    incoming(id, i, 1, 0);
    CHECK(readable(listener, 1500) == 1);
    int fd = accept(listener, NULL, NULL);
    CHECK(fd >= 0);
    uint8_t header[] = {'A','P','S','1',selector,7,0x10,5,4,3,2,1,0x20,1,2,3,4,5};
    expect(fd, header, sizeof header);
    return fd;
}
static void exchange(int listener, uint8_t id, int i, uint8_t selector) {
    int fd = session(listener, id, i, selector);
    data(id, 0);
    expect(fd, peer, 6);
    int n = sent;
    CHECK(write(fd, "first", 5) == 5);
    wait_for(&sent, n + 1);
    CHECK(sent_size == 5 && sent_id == id && !memcmp(outgoing,"first",5));
    CHECK(write(fd, "second", 6) == 6);
    ack(0, 0, 1);
    usleep(30000);
    CHECK(sent == n + 1);
    ack(id, 0, 0);
    wait_for(&sent, n + 2);
    CHECK(sent_size == 6 && sent_id == id && !memcmp(outgoing,"second",6));
    ack(id, 0, 0);
    lost(id, i, 0);
    eof(fd);
}
static void enable_bypass(void) {
    CHECK(access(AVH_SPP_BYPASS, F_OK));
    int fd = open(AVH_SPP_BYPASS, O_WRONLY | O_CREAT | 0200 /* O_EXCL */, 0600);
    CHECK(fd >= 0);
    close(fd);
}
static void boot(int count, int first) {
    requests = 0;
    memset(mock_stock_services, 0, 109);
    mock_stock_services[108] = count;
    for (int i = 0; i < count; ++i) {
        mock_stock_services[18*i] = 16;
        memcpy(mock_stock_services + 18*i + 2, ids[i ? 3 : first], 16);
    }
    event(0, 0x8001, power, 1);
    CHECK(!requests);
    event(0, 0x8026, local, 1);
    for (int i = 0; i < count; ++i) {
        CHECK(!requests);
        confirm(i, i ? 3 : first, 1, 0);
    }
}

int main(int argc, char **argv) {
    if (argc == 2 && !strcmp(argv[1], "android")) {
        CHECK(!BtAppRegisterBthandlecbReq(0, stock));
        CHECK(!BtAppRegisterBthandlecbReq(1, stock));
        boot(0, 0);
        CHECK(!requests);
        CHECK(!BtAppRegisterBthandlecbReq(6, stock));
        CHECK(requests == 1 && !memcmp(requested[0], ids[0], 16));
        confirm(1, 0, 0, 0);
        CHECK(requests == 1);
        event(0, 0x8002, power, 1);
        boot(1, 0);
        CHECK(!requests);
        printf("PASS Android-only registration, late SPP callback and stock UUID ownership\n");
        return 0;
    }
    if (argc > 1) enable_bypass();
    for (int i = 0; i <= 6; ++i) CHECK(!BtAppRegisterBthandlecbReq(i, stock));
    CHECK(BtAppRegisterBthandlecbReq(6, NULL) == 1);
    if (argc > 1) {
        CHECK(mock_callback(0) == stock && mock_callback(1) == stock && mock_callback(6) == stock);
        boot(0, 0);
        CHECK(!requests && !unlink(AVH_SPP_BYPASS));
        printf("PASS launch bypass\n");
        return 0;
    }
    CHECK(mock_callback(2) == stock && mock_callback(3) == stock);
    event(2, 0x8201, peer, 1);
    event(3, 0x8301, local, 1);
    event(0, 0x8026, local, 1);
    event(0, 0x8001, peer, 1);
    event(0, 0x8026, local, 1);
    CHECK(!requests);
    boot(1, 3);
    CHECK(requests == 1 && !memcmp(requested[0], ids[0], 16));
    event(0, 0x8026, local, 1);
    CHECK(requests == 1);
    confirm(3, 0, 0, 0);
    CHECK(requests == 2 && !memcmp(requested[1], ids[1], 16));
    confirm(1, 1, 0, 0);
    CHECK(requests == 3 && !memcmp(requested[2], ids[2], 16));
    confirm(4, 2, 0, 0);
    incoming(0, 3, 1, 1);
    data(0, 1);
    ack(0, 0, 1);
    lost(0, 3, 1);
    incoming(3, 3, 0, 1);
    CHECK(!disconnected);
    flags = 0x96;
    incoming(3, 0, 1, 0); /* ENOENT */
    CHECK(disconnected == 4);
    lost(3, 0, 0);

    struct sockaddr_un a = {AF_UNIX, AVH_SPP_SOCKET};
    int l = socket(AF_UNIX, SOCK_STREAM, 0);
    CHECK(l >= 0 && !bind(l, (struct sockaddr *)&a, sizeof a));
    disconnected = 0;
    incoming(1, 1, 1, 0); /* ECONNREFUSED */
    CHECK(disconnected == 2);
    lost(1, 1, 0);
    CHECK(!listen(l, 2));
    int denied[] = {-1,0,6,0x12,0x14,0x16};
    for (unsigned i = 0; i < sizeof denied / sizeof denied[0]; ++i) {
        disconnected = 0;
        flags = denied[i];
        incoming(3, 0, flags != 0x16, 0);
        CHECK(disconnected == 4 && !readable(l, 0));
        lost(3, 0, 0);
    }
    flags = 0x96;
    exchange(l, 3, 0, 8);
    exchange(l, 1, 1, 4);
    exchange(l, 4, 2, 3);
    int fd = session(l, 1, 1, 4);
    disconnected = 0;
    close(fd);
    wait_for(&disconnected, 2);
    lost(1, 1, 0);
    fd = session(l, 3, 0, 8);
    flags = 0x12;
    eof(fd);
    lost(3, 0, 0);
    flags = 0x16;
    event(0, 0x8002, power, 1);
    boot(1, 2); /* already owns ...caff */
    confirm(1, 0, 0, 0);
    confirm(3, 1, 0, 0);
    CHECK(requests == 2);
    incoming(0, 2, 1, 1);
    lost(0, 2, 1);
    event(0, 0x8002, power, 1);
    boot(1, 3);
    confirm(0, 0, 0, 0); /* malformed success reusing an occupied ID */
    data(0, 1);
    confirm(1, 1, 0, 7); /* asynchronous failure is not an assignment */
    data(1, 1);
    CHECK(requests == 3);
    confirm(2, 2, 0, 0);
    fd = session(l, 2, 2, 3);
    int n = sent;
    CHECK(write(fd, "fail", 4) == 4);
    wait_for(&sent, n + 1);
    ack(2, 5, 0);
    eof(fd);
    lost(2, 2, 0);
    event(0, 0x8002, power, 1);
    rejected = 1;
    boot(0, 0);
    CHECK(requests == 3);
    data(2, 1);
    rejected = 0;
    event(0, 0x8002, power, 1);
    boot(3, 3);
    confirm(3, 0, 0, 0);
    confirm(4, 1, 0, 0);
    CHECK(requests == 2); /* preserve an outbound slot */
    fd = session(l, 4, 1, 4);
    enable_bypass();
    eof(fd);
    lost(4, 1, 0);
    CHECK(retired == ((1 << 3) | (1 << 4)));
    event(0, 0x8002, power, 1);
    boot(0, 0);
    CHECK(!requests);
    incoming(4, 1, 1, 1);
    CHECK(!readable(l, 0));
    CHECK(!unlink(AVH_SPP_BYPASS));
    close(l);
    CHECK(!unlink(AVH_SPP_SOCKET));
    printf("PASS stock forwarding, sequential registration, security, APS1, bidirectional paced relay, disconnect, collisions, bypass\n");
    return 0;
}
#endif
#endif
