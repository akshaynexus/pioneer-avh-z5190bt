/* Covers Pioneer already keeps for its own USB and iPod screens (India 8.11).
 * The media handler at 0x20369024 has the artwork written to the slot the
 * screens are not showing, marks it with 0x20371fac and posts a UI event:
 *   0x10f via 0x2038863c  USB screen 0x205642fc, byte 1 = ready
 *   0x1fc via 0x203811a8  iPod artwork control 0x205bf3e0, byte 1 = ready
 * Those are the only two posters of either code. A stock screen flips to the
 * new slot with 0x20371ea4 when it draws it. Material only observes the event
 * and reads: 0x20371f88, 0x20371fc4 and 0x20372060 have no side effects.
 * No verified Bluetooth artwork producer was found in this build. */
#ifndef AVH811_ART_H
#define AVH811_ART_H
#include <stddef.h>
#include <stdint.h>

/* panel/src/home/art.rs */
extern int32_t material_native_cover(uint32_t focus, uint32_t session, uint32_t item,
                                     const uint8_t *slot, size_t len, uint32_t event);

extern uint32_t stock_art_pending(void);
extern const uint8_t *stock_art_current(void);
extern const uint8_t *stock_art_spare(void);

enum {
    AVH_ART_USB_EVENT = 0x10f,
    AVH_ART_IPOD_EVENT = 0x1fc,
    AVH_ART_BASE = 0xa036d698u,
    AVH_ART_SLOT = 0x4b010u
};
_Static_assert(AVH_ART_SLOT % 4 == 0 && AVH_ART_BASE % 4 == 0, "aligned art slots");

struct avh_art_job {
    uint32_t session, item, event, bytes;
    const uint8_t *slot;
};

/* Task 31 owns this one-shot hint. Never keep the event payload pointer. */
static struct { uint32_t code, session, file; } avh_art_request;
enum { AVH_ART_CLEAR = 1 };
static inline void avh_art_event(uint32_t code, const void *data, uint32_t session) {
    uintptr_t at = (uintptr_t)data;
    avh_art_request.code = AVH_ART_CLEAR;
    avh_art_request.session = session;
    avh_art_request.file = avh_usb_file();
    if (at >= 0xa0000000u && at < 0xa1600000u && *(const volatile uint8_t *)data == 1)
        avh_art_request.code = code;
}

/* Sample only the two addresses produced by the stock slot getters. */
static inline void avh_art_read(struct avh_art_job *job) {
    if (avh_art_request.code == AVH_ART_CLEAR || avh_art_request.file != avh_usb_file())
        return;
    const uint8_t *slot = stock_art_pending() ? stock_art_spare() : stock_art_current();
    uintptr_t at = (uintptr_t)slot;
    if (at != AVH_ART_BASE && at != AVH_ART_BASE + AVH_ART_SLOT)
        return;
    uint32_t header = avh_art_request.code == AVH_ART_USB_EVENT ? 0x10u : 0x21u;
    uint32_t length = ((const volatile uint32_t *)(const void *)slot)[3];
    if (!length || length > AVH_ART_SLOT - header)
        return;
    job->slot = slot;
    job->event = avh_art_request.code;
    job->bytes = header + length;
}
#endif
