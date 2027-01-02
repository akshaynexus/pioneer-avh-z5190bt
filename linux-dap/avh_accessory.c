/*
 * CVJ2791-G 8.11 only. Mirror the six public iAP2 identification fields
 * accepted by the wired middleware, before that middleware builds its USB
 * identification message. No access to authentication traffic or phone data.
 */
#include "avh_dap_sys.h"

#ifndef AVH_ACCESSORY_PATH
#define AVH_ACCESSORY_PATH "/run/avh-accessory"
#endif
/* Pioneer may supply the fields only during a wired session. The receiver
 * reads this copy after a restart. Owner only, on the unit's own storage. */
#ifndef AVH_ACCESSORY_SAVED
#define AVH_ACCESSORY_SAVED "/data/conf/avh-accessory"
#endif
#ifndef AVH_ACCESSORY_BYPASS
#define AVH_ACCESSORY_BYPASS "/tmp/avh-bypass"
#endif
extern int mkstemp(char *pattern);
typedef int (*accessory_setter)(const unsigned char *);
AVH_EXPORT int iapSetAccessoryInfo(const unsigned char *info);

__attribute__((constructor))
static void init_accessory(void) {
    avh_strip_ld_preload("libavh_accessory.so");
    unlink(AVH_ACCESSORY_PATH);
}

static void replace(const char *path, char *tmp, const unsigned char *record, size_t size) {
    int fd = mkstemp(tmp);
    if (fd < 0) return;
    long count = write(fd, record, size);
    int rc = close(fd);
    if (rc || count != (long)size || rename(tmp, path)) unlink(tmp);
}

static void publish(const unsigned char *info) {
    /* iapDeviceManagerSetAccessoryInfo copies 0x128 bytes. Only consume the
     * fields used by iapSetiAP2IdentifyParameter cases 0 to 5. Drop any
     * padding after the first NUL. Keep the serial in owner-only tmpfs. */
    static const size_t offsets[] = {0x04, 0x8a, 0x4a, 0xca};
    unsigned char record[4 + 4*64 + 6] = {'A','V','I','1'};
    unsigned mask = info[0] | ((unsigned)info[1] << 8);
    if ((mask & 0x1e2u) != 0x1e2u) return;
    for (size_t i = 0; i < 4; ++i) {
        const unsigned char *s = info + offsets[i];
        size_t n = 0;
        while (n < 64 && s[n] != 0) ++n;
        if (!n || n == 64) return;
        memcpy(record + 4 + i*64, s, n);
    }
    for (size_t i = 0; i < 6; ++i) {
        if (info[0x44 + i] > 9) return;
        record[260 + i] = info[0x44 + i];
    }
    char tmp[] = AVH_ACCESSORY_PATH ".XXXXXX", keep[] = AVH_ACCESSORY_SAVED ".XXXXXX";
    replace(AVH_ACCESSORY_PATH, tmp, record, sizeof record);
    /* Flash is written only when the fields change. */
    unsigned char old[sizeof record + 1];
    int fd = open(AVH_ACCESSORY_SAVED, O_RDONLY | O_CLOEXEC);
    long count = fd < 0 ? 0 : read(fd, old, sizeof old);
    if (fd >= 0) close(fd);
    if (count != (long)sizeof record || memcmp(old, record, sizeof record))
        replace(AVH_ACCESSORY_SAVED, keep, record, sizeof record);
}

AVH_EXPORT int iapSetAccessoryInfo(const unsigned char *info) {
    int saved = errno;
    accessory_setter forward = (accessory_setter)dlsym(RTLD_NEXT, "iapSetAccessoryInfo");
    if (!forward || forward == iapSetAccessoryInfo) {
        unlink(AVH_ACCESSORY_PATH);
        errno = saved;
        return 4; /* middleware unavailable */
    }
    errno = saved;
    int result = forward(info);
    saved = errno;
    unlink(AVH_ACCESSORY_PATH);
    if (!result && info && access(AVH_ACCESSORY_BYPASS, F_OK) != 0) publish(info);
    errno = saved;
    return result;
}
