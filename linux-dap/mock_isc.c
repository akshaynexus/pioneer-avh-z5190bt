/*
 * mock_isc.c - Lightweight mock libisc.so for testing libavh_isc_bridge.so
 * via real LD_PRELOAD interception on both host x86_64 and ARMv7 qemu-arm.
 */
#include "avh_dap_sys.h"

#define MOCK_ISC_MAX_QUEUE 32u

typedef struct mock_isc_item {
    uint8_t data[128];
    int     rc;
    int     err;
    int     copy_len;
} mock_isc_item_t;

static mock_isc_item_t g_queue[MOCK_ISC_MAX_QUEUE];
static uint32_t        g_head = 0u;
static uint32_t        g_tail = 0u;
static int             g_calls = 0;
static int             g_last_ch = -1;

AVH_EXPORT
void mock_isc_reset(void) {
    g_head = 0u;
    g_tail = 0u;
    g_calls = 0;
    g_last_ch = -1;
}

AVH_EXPORT
void mock_isc_push(const void *data, int copy_len, int rc, int err) {
    if (g_tail >= MOCK_ISC_MAX_QUEUE) return;
    mock_isc_item_t *it = &g_queue[g_tail++];
    memset(it, 0, sizeof(*it));
    if (data && copy_len > 0) {
        if (copy_len > (int)sizeof(it->data)) copy_len = (int)sizeof(it->data);
        memcpy(it->data, data, (size_t)copy_len);
        it->copy_len = copy_len;
    }
    it->rc  = rc;
    it->err = err;
}

AVH_EXPORT
int mock_isc_call_count(void) {
    return g_calls;
}

AVH_EXPORT
int mock_isc_last_ch(void) {
    return g_last_ch;
}

AVH_EXPORT
int ISC_read(int ch, void *buf, int len) {
    g_calls++;
    g_last_ch = ch;
    if (g_head >= g_tail) {
        errno = EAGAIN;
        return -1;
    }
    const mock_isc_item_t *it = &g_queue[g_head++];
    if (it->copy_len > 0 && buf && len > 0) {
        int n = (it->copy_len < len) ? it->copy_len : len;
        memcpy(buf, it->data, (size_t)n);
    }
    if (it->err != 0) {
        errno = it->err;
    }
    return it->rc;
}
