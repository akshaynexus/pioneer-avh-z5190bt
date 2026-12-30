/* Read-only, opt-in media player on the desktop VM. Never mapped on the receiver.
 * The emulator publishes a complete snapshot between synchronous CPU slices. */
#ifndef AVH_VM_MEDIA_H
#define AVH_VM_MEDIA_H
#include "../material_home.h"
#define VM_MEDIA_BASE 0x112000u
#define VM_MEDIA_SIZE 0x7000u
struct vm_media {
    uint32_t seq, art_revision, art_len;
    struct material_now_with_album track;
    uint8_t blocks[MATERIAL_COVER_BYTES];
    uint8_t wireless[4]; /* state, configured, platform, error */
};
_Static_assert(sizeof(struct vm_media) == 16 + 352 + MATERIAL_COVER_BYTES &&
               sizeof(struct vm_media) <= VM_MEDIA_SIZE, "VM media layout");
#endif
