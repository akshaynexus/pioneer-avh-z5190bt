/* PRF1 controller <-> Linux preference store protocol.
 *
 * Controller -> Linux: ISC service 0, command 0xd4. Payload:
 *   'P' 'R' 'F' '1', op, sequence, record length, 0, record
 * A load is padded to 16 bytes; a save carries the 96-byte record.
 * Linux -> controller: service 16, command 0xd4, the same header with
 * op | 0x80 and a status in byte 7. Each direction fits one ISC message
 * (stock limit: 120 payload bytes).
 *
 * state/src/prefs.rs owns the record. Linux checks only its envelope. */
#ifndef AVH_PREFS_PROTOCOL_H
#define AVH_PREFS_PROTOCOL_H
#include <stdint.h>

enum {
    PREFS_RECORD = 96,
    PREFS_HEADER = 8,
    PREFS_SHORT = 16,
    PREFS_LONG = PREFS_HEADER + PREFS_RECORD,
    PREFS_SERVICE = 16,
    PREFS_LINUX_VERSION = 823,
    PREFS_LOAD = 1,
    PREFS_SAVE = 2,
    PREFS_ACK = 0x80
};
enum {
    PREFS_OK,        /* load: record attached; save: on flash */
    PREFS_EMPTY,     /* nothing stored yet */
    PREFS_CORRUPT,   /* stored or offered record failed its check */
    PREFS_VOLATILE,  /* /data is RAM: nothing would survive */
    PREFS_NOT_READY, /* /data is not mounted yet */
    PREFS_IO         /* read or write failed */
};

static inline void prefs_header(uint8_t *p, unsigned op, unsigned seq,
                                unsigned length, unsigned status) {
    p[0] = 'P';
    p[1] = 'R';
    p[2] = 'F';
    p[3] = '1';
    p[4] = (uint8_t)op;
    p[5] = (uint8_t)seq;
    p[6] = (uint8_t)length;
    p[7] = (uint8_t)status;
}
static inline int prefs_magic(const uint8_t *p) {
    return p[0] == 'P' && p[1] == 'R' && p[2] == 'F' && p[3] == '1';
}
/* CRC-32 (IEEE) over the record except its own last four bytes. */
static inline uint32_t prefs_crc(const uint8_t *record) {
    uint32_t crc = 0xffffffffu;
    for (unsigned i = 0; i < PREFS_RECORD - 4; ++i) {
        crc ^= record[i];
        for (unsigned bit = 0; bit < 8; ++bit)
            crc = (crc >> 1) ^ (0xedb88320u & (0u - (crc & 1u)));
    }
    return ~crc;
}
static inline uint32_t prefs_stored_crc(const uint8_t *record) {
    const uint8_t *p = record + PREFS_RECORD - 4;
    return p[0] | (uint32_t)p[1] << 8 | (uint32_t)p[2] << 16 | (uint32_t)p[3] << 24;
}
static inline int prefs_record_valid(const uint8_t *r) {
    return r[0] == 'A' && r[1] == 'V' && r[2] == 'H' && r[3] == 'P' && r[4] == 1 &&
           r[5] == PREFS_RECORD && prefs_crc(r) == prefs_stored_crc(r);
}
#endif
