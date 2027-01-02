/* AVD1 controller <-> Linux diagnostics and Wi-Fi status, overlay only
 * (Linux 823 and later). Same 16 byte ISC payload and CRC as VOL1.
 *
 * Controller to Linux, byte 4 is the kind:
 *   'E' event    [5] tag, [6] a, [7] b, [8..11] value, [12] seq
 *   'S' state    [5] front source, [6] external mode, [7] Bluetooth bits
 *                (connected bit 0, playback bits 1..2, audio enabled
 *                bit 3, active slot bits 4..6), [8] master volume, [9] mute,
 *                [10] dimmer mode, [11] backlight duty, [12] Material
 *                brightness request, [13] wheel mode
 *   'Q' query    [5..8] nonzero sequence
 * Event tag 23 (material_off) means Material is off for this boot. a is
 *   1 recovery hold on Pioneer Home, value = ms held
 *   2 too little stock heap, value = heap end
 *   3 stack guard damaged, value = request
 *   4 UI request failed, value = request << 16 | error
 *   5 no frame reached the screen, value = ms waited
 * Event tag 24 (material_wait) explains a pending automatic opening. a is
 *   1 touch on Pioneer Home, value = x << 16 | y (first one only)
 *   2 popup, camera or held redraw over Home, value = flags
 *   3 unexpected display format, value = descriptor
 *   4 stock redraw outstanding, 5 phone call, 6 priority window or speech
 * Event tag 25 (material_home) means Pioneer opened source window a by itself
 *   and Material asked for Home again. b = attempt, value = front source
 * Event tag 26 (frame_copy) splits the copy time of the frames event before
 *   it, for the same 2 s. a = write-only copies, b = exchange copies
 *   value bits 0..11 ms copying pixels, 12..23 ms inside Pioneer's flip,
 *   24..30 percent of the screen copied per frame, 31 write-combining on
 * Linux to controller:
 *   'N' network  [5] state, [6] configured, [7] platform, [8] error, [9..12] sequence
 * Bytes [14..15] hold the CRC. Nothing carries names, numbers or addresses. */
#ifndef AVH_DIAG_H
#define AVH_DIAG_H
#include "avh_phone_volume.h"

#define AVH_DIAG_MAGIC 0x31445641u /* "AVD1" */
enum { DIAG_EVENT = 'E', DIAG_STATE = 'S', DIAG_QUERY = 'Q', DIAG_NET = 'N',
       DIAG_LENGTH = VOL_LENGTH, DIAG_MIN_LINUX = 823 };

static inline void diag_seal(uint8_t *p, uint8_t kind) {
    vol_put(p, AVH_DIAG_MAGIC);
    p[4] = kind;
    uint16_t c = vol_crc(p);
    p[14] = (uint8_t)c;
    p[15] = (uint8_t)(c >> 8);
}
static inline int diag_valid(const uint8_t *p) {
    return vol_get(p) == AVH_DIAG_MAGIC && vol_crc(p) == (p[14] | (p[15] << 8));
}
#endif
