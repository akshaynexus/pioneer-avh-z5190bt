/* Bluetooth cover art, Linux -> controller. The controller asks with a VOL1
 * request (op VOL_ART, ticket = generation << 16 | next chunk). Linux answers
 * with up to ART_WINDOW chunks of the current JPEG on the same service. Asking
 * for a chunk past the end gets one empty "still current" frame. No art, or art
 * for a track that has since changed, gets no answer.
 *
 * Frame: "ART1", request serial u32, generation u16, total bytes u16,
 * chunk index u16, CRC16 u16, 88 data bytes (zero padded). Little endian. */
#ifndef AVH_ART_H
#define AVH_ART_H
#include <stdint.h>

enum {
    ART_LENGTH = 104,
    ART_DATA = 88,
    ART_WINDOW = 32,
    ART_MAX = 48 * 1024
};
#define ART_MAGIC 0x31545241u

static inline unsigned art_chunks(unsigned total) {
    return (total + ART_DATA - 1) / ART_DATA;
}
/* CRC16-CCITT over the frame except the CRC field itself. */
static inline uint16_t art_crc(const uint8_t *p) {
    uint16_t crc = 0xffff;
    for (unsigned i = 0; i < ART_LENGTH; ++i) {
        if (i == 14 || i == 15) continue;
        crc ^= (uint16_t)(p[i] << 8);
        for (unsigned j = 0; j < 8; ++j)
            crc = (uint16_t)((crc << 1) ^ ((crc & 0x8000) ? 0x1021 : 0));
    }
    return crc;
}
#endif
