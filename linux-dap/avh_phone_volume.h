/* VOL1 controller <-> Linux protocol. The low byte of a ticket is the last
 * confirmed AVRCP level + 1, high bytes are a single-use stream revision.
 * A step is conditional on that exact snapshot, never an absolute UI value. */
#ifndef AVH_PHONE_VOLUME_H
#define AVH_PHONE_VOLUME_H
#include <stdint.h>

/* VOL_ART shares the request framing; see avh_art.h for its replies. */
enum { VOL_QUERY = 0, VOL_DOWN = 1, VOL_UP = 2, VOL_ART = 3, VOL_REPLY = 0x80,
       VOL_SERVICE = 16, VOL_LENGTH = 16 };
static inline uint32_t vol_get(const uint8_t *p) {
    return p[0] | (uint32_t)p[1] << 8 | (uint32_t)p[2] << 16 | (uint32_t)p[3] << 24;
}
static inline void vol_put(uint8_t *p, uint32_t v) {
    for (unsigned i = 0; i < 4; ++i) p[i] = (uint8_t)(v >> (8*i));
}
static inline uint16_t vol_crc(const uint8_t *p) {
    uint16_t crc = 0xffff;
    for (unsigned i = 0; i < 14; ++i) {
        crc ^= (uint16_t)p[i] << 8;
        for (unsigned j = 0; j < 8; ++j)
            crc = (uint16_t)((crc << 1) ^ ((crc & 0x8000) ? 0x1021 : 0));
    }
    return crc;
}
static inline void vol_pack(uint8_t *p, uint32_t seq, uint32_t ticket, uint8_t op) {
    vol_put(p, 0x314c4f56u);
    vol_put(p+4, seq);
    vol_put(p+8, ticket);
    p[12] = op;
    p[13] = 0;
    uint16_t c = vol_crc(p);
    p[14] = (uint8_t)c;
    p[15] = (uint8_t)(c >> 8);
}
static inline int vol_valid(const uint8_t *p) {
    return vol_get(p) == 0x314c4f56u && vol_get(p+4) && !p[13] &&
           vol_crc(p) == (p[14] | (p[15] << 8));
}
static inline int vol_ticket(uint32_t v) {
    return (v >> 8) && (v & 255) && (v & 255) <= 128;
}
static inline int vol_request(const uint8_t *p) {
    return vol_valid(p) && (p[12] == VOL_ART ||
           (p[12] == VOL_QUERY ? !vol_get(p+8) :
           (p[12] == VOL_UP || p[12] == VOL_DOWN) && vol_ticket(vol_get(p+8))));
}
#endif
