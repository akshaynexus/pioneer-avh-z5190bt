/* In funcmng's ISC reader. Only fixed labels and numeric values enter the
 * bounded tmpfs log. Never forward the private receiver JSON or stack logs. */
#ifndef AVH_DIAG_LINUX_H
#define AVH_DIAG_LINUX_H
#include "avh_diag.h"

#if defined(__arm__) && !defined(AVH_DAP_USE_SYSROOT)
#define O_APPEND 02000
#define EPERM 1
#endif
#ifndef AVH_DIAG_LOG
#define AVH_DIAG_LOG "/run/avh-diag.log"
#endif
#ifndef AVH_DIAG_STATUS
#define AVH_DIAG_STATUS "/run/avh-wireless.status"
#endif
#ifndef AVH_DIAG_PROFILE
#define AVH_DIAG_PROFILE "/etc/avh-wireless.json"
#endif
#define AVH_DIAG_LOG_MAX (48 * 1024)

typedef int (*fn_ISC_write_t)(int, int, const void *, int);

static void diag_append(const char *line, size_t n) {
    int flags = O_WRONLY | O_CREAT | O_APPEND | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK;
    int fd = open(AVH_DIAG_LOG, flags, 0600);
    if (fd < 0) return;
    long size = lseek(fd, 0, SEEK_END);
    if (size < 0 || size > AVH_DIAG_LOG_MAX - (long)n) {
        close(fd);
        if (size < 0 || rename(AVH_DIAG_LOG, AVH_DIAG_LOG ".1")) return;
        fd = open(AVH_DIAG_LOG, flags, 0600);
        if (fd < 0) return;
    }
    (void)write(fd, line, n);
    close(fd);
}

static void diag_record(const uint8_t *p) {
    /* Same allow-list as linux_link_note. No generic action arguments. */
    static const char *const tags[] = {
        [2] = "material_open", [3] = "material_release",
        [4] = "pioneer_enter", [5] = "pioneer_return",
        [6] = "source_select", [7] = "source_reject",
        [9] = "volume_osd", [10] = "volume_cmd", [11] = "light",
        [14] = "bt_event", [15] = "log_export", [17] = "light_error",
        [18] = "key", [19] = "steering", [20] = "window", [21] = "button",
        [22] = "frames", [23] = "material_off", [24] = "material_wait",
        [25] = "material_home", [26] = "frame_copy"
    };
    struct timespec now = {0, 0};
    (void)clock_gettime(CLOCK_MONOTONIC, &now);
    char line[224];
    int n;
    if (p[4] == DIAG_EVENT) {
        if (p[5] >= sizeof tags / sizeof *tags || !tags[p[5]]) return;
        n = snprintf(line, sizeof line, "%ld event=%s a=%u b=%u value=%u seq=%u\n",
                     (long)now.tv_sec, tags[p[5]], p[6], p[7], (unsigned)vol_get(p + 8), p[12]);
    } else if (p[4] == DIAG_STATE) {
        n = snprintf(line, sizeof line,
                     "%ld state front=%u ext=%u bt_connected=%u bt_play_state=%u "
                     "bt_audio_enabled=%u bt_slot=%u volume=%u mute=%u dimmer=%u "
                     "backlight=%u brightness_request=%u wheel=%u\n",
                     (long)now.tv_sec, p[5], p[6], p[7] & 1u, (p[7] >> 1) & 3u,
                     (p[7] >> 3) & 1u, (p[7] >> 4) & 7u, p[8], p[9], p[10], p[11],
                     p[12], p[13]);
    } else {
        n = snprintf(line, sizeof line, "%ld net state=%u configured=%u platform=%u error=%u\n",
                     (long)now.tv_sec, p[5], p[6], p[7], p[8]);
    }
    if (n > 0 && (size_t)n < sizeof line) diag_append(line, (size_t)n);
}

/* The only two writers use compact, ordered JSON. Match their exact prefix
 * instead of searching inside a free-form error or SSID. Reject overflows. */
static int diag_number(const char **cursor, const char *key, long limit, long *out) {
    const char *p = *cursor;
    if (strncmp(p, key, strlen(key))) return 0;
    p += strlen(key);
    if (*p < '0' || *p > '9' || (*p == '0' && p[1] != ',')) return 0;
    long n = 0;
    do {
        n = n * 10 + (*p++ - '0');
        if (n > limit) return 0;
    } while (*p >= '0' && *p <= '9');
    if (*p != ',') return 0;
    *cursor = p;
    *out = n;
    return 1;
}

/* Codes match state/src/wireless.rs. The display applies Report::validated. */
static void diag_status(uint8_t out[4]) {
    static const struct { const char *name; uint8_t code; } states[] = {
        {"HardwareUnknown", 0}, {"NoWifiDetected", 5}, {"RadioDetected", 12},
        {"DriverUnavailable", 6}, {"CalibrationRequired", 7}, {"ApReady", 3},
        {"BtAuthRequired", 8}, {"Connecting", 9}, {"TransportConnected", 4},
        {"ProjectionActive", 10}, {"Disconnected", 11}, {"ServiceUnavailable", 13},
    };
    out[0] = 14; /* malformed, oversize or unreadable */
    out[1] = out[2] = out[3] = 0;
    int fd = open(AVH_DIAG_STATUS, O_RDONLY | O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC, 0);
    if (fd < 0) {
        if (errno == ENOENT) out[0] = access(AVH_DIAG_PROFILE, F_OK) && errno == ENOENT ? 15 : 0;
        return;
    }
    char json[1024];
    long len = read(fd, json, sizeof json);
    close(fd);
    if (len < 13 || len >= (long)sizeof json || json[len - 1] != '\n' ||
        json[len - 2] != '}' || memcmp(json, "{\"state\":\"", 10)) return;
    json[len] = 0;
    if (strlen(json) != (size_t)len) return;
    const char *at = json + 10;
    unsigned i = 0;
    for (; i < sizeof states / sizeof *states; ++i) {
        size_t n = strlen(states[i].name);
        if (!strncmp(at, states[i].name, n) && at[n] == '"') {
            at += n + 1;
            break;
        }
    }
    if (i == sizeof states / sizeof *states) return;
    uint8_t state = states[i].code;
    if (!strcmp(at, ",\"bus\":\"usb\"}\n")) {
        /* The watcher cannot attest a running phone session. */
        if (state == 12) out[0] = 2;
        else if (state == 5 || state == 6 || state == 13) out[0] = state;
        return;
    }
    long owner, configured, platform, error;
    if (!diag_number(&at, ",\"owner_pid\":", 99999999, &owner) ||
        !diag_number(&at, ",\"configured\":", 3, &configured) ||
        !diag_number(&at, ",\"platform\":", 2, &platform) ||
        !diag_number(&at, ",\"error\":", 10, &error) ||
        strncmp(at, ",\"interface\":", 13) || (platform & ~configured)) return;
    if (owner < 1 || (kill((int)owner, 0) && errno != EPERM)) {
        out[0] = 13;
        return;
    }
    if (state == 12) {
        at += 13;
        if (*at == '"') {
            at = strchr(at + 1, '"');
            if (!at) return;
            ++at;
        } else if (!strncmp(at, "null", 4)) at += 4;
        else return;
        if (!strncmp(at, ",\"bus\":\"usb\",", 13)) state = 2;
        else if (!strncmp(at, ",\"bus\":\"sdio\",", 14)) state = 1;
    }
    out[0] = state;
    out[1] = (uint8_t)configured;
    out[2] = (uint8_t)platform;
    out[3] = (uint8_t)error;
}

static void diag_handle(const uint8_t *p, fn_ISC_write_t write_fn) {
    if (!diag_valid(p)) return;
    if (p[4] == DIAG_EVENT || p[4] == DIAG_STATE) {
        diag_record(p);
        return;
    }
    if (p[4] != DIAG_QUERY || !vol_get(p + 5) || !write_fn) return;
    uint8_t reply[24] = {0x5a, 0xa5, VOL_SERVICE, 0, 0xd4, 0, 24, 0};
    uint8_t *out = reply + 8;
    diag_status(out + 5);
    vol_put(out + 9, vol_get(p + 5));
    diag_seal(out, DIAG_NET);
    /* Preserve state changes even when the Wi-Fi dongle must be removed
     * to plug in the export drive. */
    static _Atomic uint32_t last;
    uint32_t report = vol_get(out + 5) | 0x80000000u;
    if (atomic_exchange_explicit(&last, report, memory_order_relaxed) != report)
        diag_record(out);
    (void)write_fn(0, 0, reply, (int)sizeof reply);
}
#endif
