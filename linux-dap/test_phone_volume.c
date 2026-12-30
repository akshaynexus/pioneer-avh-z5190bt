/* Full preload chain with two stock endpoints substituted, no Bluetooth radio. */
#include "avh_dap_sys.h"
#include "avh_phone_volume.h"
typedef void (*callback)(uint16_t, void *);

#ifdef AVH_VOLUME_MOCK
AVH_EXPORT uint32_t av_args[4];
AVH_EXPORT uint8_t av_target[2], av_reply[24];
AVH_EXPORT _Atomic int av_sets, av_replies;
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
    if (ch || flags || len != 24) return -1;
    memcpy(av_reply, buf, 24);
    ++av_replies;
    return len;
}
#else
extern uint32_t av_args[4];
extern uint8_t av_target[2], av_reply[24];
extern _Atomic int av_sets, av_replies;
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
    return 0;
}
#endif
