/* Full preload chain with two stock endpoints substituted, no Bluetooth radio. */
#include "avh_dap_sys.h"
#include "avh_phone_volume.h"
#include "avh_art.h"
typedef void (*callback)(uint16_t, void *);

#ifdef AVH_VOLUME_MOCK
AVH_EXPORT uint32_t av_args[4];
AVH_EXPORT uint8_t av_target[2], av_reply[24];
AVH_EXPORT _Atomic int av_sets, av_replies;
/* Cover art endpoints. */
AVH_EXPORT uint8_t art_mask, art_handle[8], art_phone_state, art_frames[ART_WINDOW][8 + ART_LENGTH];
AVH_EXPORT _Atomic int art_fetches, art_replies;
AVH_EXPORT int BtAvGetElementAttributesReq(uint8_t id, uint8_t mask) {
    (void)id;
    art_mask = mask;
    return 0;
}
AVH_EXPORT int BtAvGetLinkedThumbnailReq(uint8_t id, uint8_t n, const uint8_t *handle) {
    if (id || n != 7) return 1;
    memcpy(art_handle, handle, 7);
    ++art_fetches;
    return 0;
}
AVH_EXPORT uint8_t btGetCoverArtState(uint8_t id) { return id ? 1 : art_phone_state; }
AVH_EXPORT int BtAvNotiRegisterReq(uint8_t id, uint32_t mask, uint32_t period, uint32_t ctx) {
    av_args[0] = id; av_args[1] = mask; av_args[2] = period; av_args[3] = ctx;
    return 0;
}
AVH_EXPORT int BtAvSetAbsoluteVolReq(uint8_t id, uint8_t level) {
    av_target[0] = id; av_target[1] = level;
    ++av_sets;
    return 0;
}
AVH_EXPORT int ISC_write(int ch, int flags, const void *buf, int len) {
    if (!ch && !flags && len == 8 + ART_LENGTH) {
        int at = art_replies % ART_WINDOW;
        memcpy(art_frames[at], buf, len);
        ++art_replies;
        return len;
    }
    if (ch || flags || len != 24) return -1;
    memcpy(av_reply, buf, 24);
    ++av_replies;
    return len;
}
#else
extern uint32_t av_args[4];
extern uint8_t av_target[2], av_reply[24];
extern _Atomic int av_sets, av_replies;
extern uint8_t art_mask, art_handle[8], art_phone_state, art_frames[ART_WINDOW][8 + ART_LENGTH];
extern _Atomic int art_fetches, art_replies;
extern int BtAvGetElementAttributesReq(uint8_t, uint8_t);
extern int usleep(unsigned);
extern void mock_isc_push(const void *, int, int, int);
extern void mock_isc_reset(void);
extern int ISC_read(int, void *, int);
extern callback mock_callback(unsigned);
extern int BtAppRegisterBthandlecbReq(uint16_t, callback);
extern int BtAvNotiRegisterReq(uint8_t, uint32_t, uint32_t, uint32_t);
#define CHECK(x) do { if (!(x)) { fprintf(stderr,"volume FAIL %d %s\n",__LINE__,#x); _exit(1); } } while (0)
static unsigned forwarded;
static void stock(uint16_t e, void *p) { (void)e; (void)p; ++forwarded; }
static uint32_t exchange(uint32_t ticket, uint8_t op) {
    static unsigned seq;
    uint8_t msg[24] = {0x5a,0xa5,0,0,0xd4,0,24,0}, buf[64];
    const uint8_t header[] = {0x5a,0xa5,VOL_SERVICE,0,0xd4,0,24,0};
    int count = av_replies;
    vol_pack(msg+8, ++seq, ticket, op);
    mock_isc_reset();
    /* A bad checksum must be drained, never delivered to either endpoint. */
    msg[22] ^= 1;
    mock_isc_push(msg,24,24,0);
    msg[22] ^= 1;
    mock_isc_push(msg,24,24,0);
    mock_isc_push("stock",5,5,0);
    CHECK(ISC_read(1,buf,sizeof buf) == 5 && !memcmp(buf,"stock",5));
    for (int i=0; i<1000 && av_replies == count; ++i) usleep(1000);
    CHECK(av_replies == count+1 && !memcmp(av_reply,header,8));
    CHECK(vol_valid(av_reply+8) && vol_get(av_reply+12) == seq && av_reply[20] == VOL_REPLY);
    return vol_get(av_reply+16);
}
/* One VOL_ART request. Returns the number of frames answered. */
static int ask(uint32_t generation, uint32_t next, int expect) {
    static unsigned serial = 1000;
    uint8_t msg[24] = {0x5a,0xa5,0,0,0xd4,0,24,0}, buf[64];
    vol_pack(msg+8, ++serial, generation << 16 | next, VOL_ART);
    art_replies = 0;
    mock_isc_reset();
    mock_isc_push(msg,24,24,0);
    mock_isc_push("stock",5,5,0);
    CHECK(ISC_read(1,buf,sizeof buf) == 5);
    for (int i=0; i<1000 && art_replies < expect; ++i) usleep(1000);
    usleep(30000);
    CHECK(art_replies == expect);
    for (int i=0; i<expect; ++i) {
        const uint8_t *f = art_frames[i], *p = f+8;
        CHECK(f[2] == VOL_SERVICE && f[4] == 0xd4 && f[6] == 8 + ART_LENGTH);
        CHECK(vol_get(p) == ART_MAGIC && vol_get(p+4) == serial);
        CHECK(art_crc(p) == (p[14] | p[15] << 8));
    }
    return expect;
}
static void attribute(callback av, uint8_t id, uint32_t attribute_id, const char *value) {
    struct { uint8_t id; uint32_t attribute; uint16_t charset, len; const uint8_t *data; } e =
        {id, attribute_id, 106, (uint16_t)strlen(value), (const uint8_t *)value};
    av(0x8333, &e);
}
static void chunk(callback av, const uint8_t *data, uint16_t len) {
    struct { uint8_t id; uint16_t len; const uint8_t *data; } e = {0, len, data};
    av(0x8342, &e);
}
static void cover_art(callback av) {
    static uint8_t jpeg[3000], got[3200];
    for (unsigned i = 0; i < sizeof jpeg; ++i) jpeg[i] = (uint8_t)(i * 7);
    jpeg[0] = 0xff; jpeg[1] = 0xd8;
    uint8_t done[4] = {0}, failed[4] = {0,0,9,0};

    /* A phone without cover art sees exactly the stock request. */
    art_phone_state = 1;
    CHECK(!BtAvGetElementAttributesReq(0, 0x7f) && art_mask == 0x7f);
    art_phone_state = 3;
    CHECK(!BtAvGetElementAttributesReq(0, 0x7f) && art_mask == 0xff);
    /* The art slot is the stack's index 0, not the phone's device id. */
    CHECK(!BtAvGetElementAttributesReq(2, 0x7f) && art_mask == 0xff);
    CHECK(!BtAvGetElementAttributesReq(0, 0x01) && art_mask == 0x01);
    CHECK(!BtAvGetElementAttributesReq(0, 0x7f));
    ask(0, 0, 0);

    unsigned before = forwarded;
    attribute(av, 0, 1, "Title");
    CHECK(forwarded == before + 1);
    attribute(av, 0, 8, "0000001");
    CHECK(forwarded == before + 1 && art_fetches == 1 && !memcmp(art_handle, "0000001", 7));
    ask(0, 0, 0);
    av(0x8341, done);
    chunk(av, jpeg, 600);
    chunk(av, jpeg + 600, 2400);
    av(0x8343, done);
    CHECK(forwarded == before + 1);

    /* 3000 bytes are 35 chunks: a window of 32, then 3, then "current". */
    ask(0, 0, ART_WINDOW);
    uint32_t generation = art_frames[0][16] | art_frames[0][17] << 8;
    CHECK(generation && (art_frames[0][18] | art_frames[0][19] << 8) == 3000);
    for (int i = 0; i < ART_WINDOW; ++i) {
        CHECK(art_frames[i][20] == i);
        memcpy(got + i * ART_DATA, art_frames[i] + 24, ART_DATA);
    }
    ask(generation, 32, 3);
    for (int i = 0; i < 3; ++i) {
        CHECK(art_frames[i][20] == 32 + i);
        memcpy(got + (32 + i) * ART_DATA, art_frames[i] + 24, ART_DATA);
    }
    CHECK(!memcmp(got, jpeg, sizeof jpeg));
    ask(generation, 35, 1);
    CHECK(art_frames[0][20] == 35);

    /* The next track hides it until its own handle is known. */
    CHECK(!BtAvGetElementAttributesReq(0, 0x7f));
    ask(generation, 35, 0);
    attribute(av, 0, 8, "0000001"); /* same album: no second download */
    CHECK(art_fetches == 1);
    ask(generation, 35, 1);

    CHECK(!BtAvGetElementAttributesReq(0, 0x7f));
    attribute(av, 0, 8, "0000002");
    CHECK(art_fetches == 2);
    /* Skipped again while loading: finish, then fetch the newer one. */
    CHECK(!BtAvGetElementAttributesReq(0, 0x7f));
    attribute(av, 0, 8, "0000003");
    CHECK(art_fetches == 2);
    chunk(av, jpeg, 200);
    av(0x8343, done);
    CHECK(art_fetches == 3 && !memcmp(art_handle, "0000003", 7));
    ask(0, 0, 0);
    /* A failed or non-JPEG transfer publishes nothing. */
    chunk(av, jpeg, 100);
    av(0x8343, failed);
    ask(0, 0, 0);
    CHECK(art_fetches == 3);
    CHECK(!BtAvGetElementAttributesReq(0, 0x7f));
    attribute(av, 0, 8, "0000004");
    chunk(av, jpeg + 2, 100);
    av(0x8343, done);
    ask(0, 0, 0);
    /* Bad handles are swallowed, not requested. */
    attribute(av, 0, 8, "123");
    attribute(av, 0, 8, "00000x1");
    CHECK(art_fetches == 4 && forwarded == before + 1);
    /* A picture that is not ready when the track is announced is asked for
     * again, also when the phone first names the previous track's. */
    for (int stale = 0; stale < 2; ++stale) {
        int fetches = art_fetches;
        CHECK(!BtAvGetElementAttributesReq(0, 0x7f));
        if (stale) attribute(av, 0, 8, "0000006");
        art_mask = 0;
        ask(0, 0, stale ? ART_WINDOW : 0);
        CHECK(!art_mask);
        usleep(400000);
        ask(0, 0, stale ? ART_WINDOW : 0);
        CHECK(art_mask == 0xff);
        art_mask = 0;
        ask(0, 0, stale ? ART_WINDOW : 0);
        CHECK(!art_mask && art_fetches == fetches);
        attribute(av, 0, 8, stale ? "0000007" : "0000006");
        CHECK(art_fetches == fetches + 1);
        ask(0, 0, 0); /* never the old picture once a new one is named */
        chunk(av, jpeg, sizeof jpeg);
        av(0x8343, done);
        ask(0, 0, ART_WINDOW);
        usleep(1000000);
        ask(0, 0, ART_WINDOW);
        CHECK(!art_mask); /* answered: no more requests */
    }
    /* A failed download is tried again. */
    CHECK(!BtAvGetElementAttributesReq(0, 0x7f));
    attribute(av, 0, 8, "0000008");
    int fetches = art_fetches;
    av(0x8343, failed);
    usleep(500000);
    ask(0, 0, 0);
    CHECK(art_fetches == fetches + 1 && !memcmp(art_handle, "0000008", 7));
    av(0x8343, failed);
    /* Losing the phone forgets its handles. */
    CHECK(!BtAvGetElementAttributesReq(0, 0x7f));
    attribute(av, 0, 8, "0000005");
    chunk(av, jpeg, 100);
    av(0x8343, done);
    ask(0, 0, 2);
    uint8_t gone[14] = {0}; gone[10] = 4;
    mock_callback(1)(0x8140, gone);
    ask(0, 0, 0);
    fprintf(stderr, "PASS Bluetooth cover art: request, fetch, windowed replies and invalidation\n");
}
int main(void) {
    CHECK(!BtAppRegisterBthandlecbReq(3, stock));
    CHECK(!BtAppRegisterBthandlecbReq(1, stock));
    callback av = mock_callback(3);
    uint8_t cap[16] = {2,0,0,0,3,0,0,0,0,16};
    uint8_t level[] = {2,60}, start[] = {2}, cfm[] = {2,0,0,0,68,0};
    uint8_t registered[12] = {2,0,0,0,5,16};
    CHECK(!BtAvNotiRegisterReq(2,5,88,99) && av_args[1] == 5);
    av(0x8305,cap);
    CHECK(!BtAvNotiRegisterReq(2,5,88,99) && av_args[0] == 2 && av_args[1] == 0x1005 &&
          av_args[2] == 88 && av_args[3] == 99);
    av(0x832c,level);
    av(0x8307,registered);
    CHECK(!exchange(0,VOL_QUERY));
    av(0x8338,start);
    uint32_t ticket = exchange(0,VOL_QUERY);
    CHECK(vol_ticket(ticket) && (ticket & 255) == 61 && !av_sets);
    CHECK(!exchange(ticket,VOL_UP) && av_sets == 1 && av_target[0] == 2 && av_target[1] == 68);
    CHECK(!exchange(ticket,VOL_UP) && av_sets == 1);
    av(0x8311,cfm);
    uint32_t newer = exchange(ticket,VOL_DOWN);
    CHECK(newer != ticket && (newer & 255) == 69 && av_sets == 1);
    level[1] = 2;
    av(0x832c,level);
    ticket = exchange(newer,VOL_UP);
    CHECK((ticket & 255) == 3 && av_sets == 1);
    CHECK(!exchange(ticket,VOL_DOWN) && av_sets == 2 && av_target[1] == 0);
    cfm[2] = 7;
    av(0x8311,cfm);
    CHECK(!exchange(0,VOL_QUERY));
    level[1] = 128;
    av(0x832c,level);
    CHECK(!exchange(0,VOL_QUERY));
    level[1] = 126;
    av(0x832c,level);
    ticket = exchange(0,VOL_QUERY);
    CHECK(!exchange(ticket,VOL_UP) && av_target[1] == 127 && av_sets == 3);
    av(0x831f,start);
    cfm[2] = 0;
    av(0x8311,cfm);
    CHECK(!exchange(ticket,VOL_UP) && av_sets == 3);
    av(0x8338,start);
    av(0x832c,level);
    ticket = exchange(0,VOL_QUERY);
    CHECK(vol_ticket(ticket));
    uint8_t lost[14] = {0}; lost[10] = 4; lost[12] = 2;
    mock_callback(1)(0x8140,lost);
    CHECK(!exchange(ticket,VOL_DOWN) && av_sets == 3 && forwarded == 14);
    fprintf(stderr,"PASS AVRCP phone volume via ISC, peer socket, confirmations and invalidation\n");
    cover_art(av);
    return 0;
}
#endif
