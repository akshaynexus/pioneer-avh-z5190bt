// SPDX-License-Identifier: MIT
#ifndef AVH_PROJECTION_VEXPRESS_H
#define AVH_PROJECTION_VEXPRESS_H

/* Match the entire NUL-separated list. A Panasonic machine alone is never
 * a fixture. Even a mixed list must carry the exact QEMU model string. */
static int avh_vm_identity(const char *ids, long count, const char *model, long length)
{
    static const char arm[] = "arm,vexpress,v2p-ca9\0arm,vexpress";
    static const char lab[] = "panasonic,gerdac-hwe\0arm,vexpress,v2p-ca9\0arm,vexpress";
    static const char gerda[] = "Gerda-C boot test on VExpress";
    static const char vexpress[] = "V2P-CA9";

    return (count == (long)sizeof(arm) && !memcmp(ids, arm, sizeof(arm)) &&
            length == (long)sizeof(vexpress) && !memcmp(model, vexpress, sizeof(vexpress))) ||
           (count == (long)sizeof(lab) && !memcmp(ids, lab, sizeof(lab)) &&
            length == (long)sizeof(gerda) && !memcmp(model, gerda, sizeof(gerda)));
}

static long avh_read_property(const char *path, char *data, size_t capacity)
{
    int fd = open(path, O_RDONLY);
    if (fd < 0)
        return -1;
    long bytes = read(fd, data, capacity);
    close(fd);
    return bytes;
}

static inline int avh_is_test_board(void)
{
    char ids[80], model[64];
    long count = avh_read_property("/sys/firmware/devicetree/base/compatible", ids, sizeof(ids));
    long length = avh_read_property("/sys/firmware/devicetree/base/model", model, sizeof(model));
    return avh_vm_identity(ids, count, model, length);
}
#endif
