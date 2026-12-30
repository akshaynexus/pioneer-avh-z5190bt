/* Minimal asynchronous command recorder. The test supplies confirmations
 * explicitly, just as the stack's scheduler does after Req returns. */
#include "avh_dap_sys.h"

typedef void (*callback)(uint16_t, void *);
static callback handlers[12];
AVH_EXPORT uint8_t mock_stock_services[109];
AVH_EXPORT uint8_t requested[3][16];
AVH_EXPORT int requests, rejected, retired;
AVH_EXPORT _Atomic int sent, disconnected, flags;
AVH_EXPORT uint8_t outgoing[1024], sent_id;
AVH_EXPORT uint16_t sent_size;

AVH_EXPORT int BtAppRegisterBthandlecbReq(uint16_t slot, callback cb) {
    if (slot >= 12 || handlers[slot]) return 1;
    handlers[slot] = cb;
    return 0;
}
AVH_EXPORT callback mock_callback(unsigned slot) { return handlers[slot]; }

AVH_EXPORT int BtSppActiveServerReq(uint16_t n, const uint8_t *id,
                                     uint16_t len, const char *name,
                                     uint16_t port_len, const char *port) {
    if (n != 16 || !id || !name || !len || strlen(name) != len ||
        port_len || port || requests >= 3) return 1;
    memcpy(requested[requests++], id, n);
    return rejected;
}
AVH_EXPORT int BtSppDeactiveServerReq(uint8_t id) {
    retired |= 1 << id;
    return 0;
}
AVH_EXPORT int BtCmSppExtendUuidDisconReq(uint8_t id) {
    atomic_store(&disconnected, id + 1);
    return 0;
}
AVH_EXPORT uint8_t BTM_GetSecurityFlags(const uint8_t *addr, uint8_t *out) {
    static const uint8_t expected[] = {0x20,1,2,3,4,5};
    int value = atomic_load(&flags);
    if (memcmp(addr, expected, 6) || value < 0) return 0;
    *out = (uint8_t)value;
    return 1;
}
AVH_EXPORT int BtSppDataSendReq(uint8_t id, uint16_t len, const void *data) {
    if (!len || len > 512 || !data) return 1;
    memcpy(outgoing, data, len);
    sent_id = id;
    sent_size = len;
    atomic_fetch_add(&sent, 1);
    return 0;
}
