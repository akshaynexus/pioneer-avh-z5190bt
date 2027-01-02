/*
 * avh_isc_bridge.c - funcmng LD_PRELOAD ISC bridge (libavh_isc_bridge.so).
 *
 * Loaded ONLY into Pioneer's funcmng process. Interposes:
 *   int ISC_read(int ch, void *buf, int len)
 *
 * Behavior:
 *   - Constructor immediately strips libavh_isc_bridge.so from LD_PRELOAD so
 *     funcmng's fork/execv children NEVER inherit this library.
 *   - Resolves real ISC_read via dlsym(RTLD_NEXT, "ISC_read") with fallback
 *     dlopen("libisc.so", RTLD_LAZY | RTLD_NOLOAD) -> RTLD_LAZY | RTLD_LOCAL.
 *   - On ch == 1 and real_rc >= 24, checks for private 24-byte DAP1 or DAP2:
 *     DAP1 (original, also clears any previous delay/high-pass) uses
 *       [0..7]   header = { 0x5a, 0xa5, 0x00, 0x00, 0xd4, 0x00, 0x18, 0x00 }
 *       [8..11]  magic  = { 'D', 'A', 'P', '1' }
 *       [12]     enabled        (0..1)
 *       [13]     profile        (0..5)
 *       [14]     ieq            (0..5)
 *       [15]     dialogue       (0..3)
 *       [16]     bass_enhancer  (0..1)
 *       [17]     volume_leveler (0..1)
 *       [18]     virtualizer    (0..2)
 *       [19]     stereo_width   (50..150)
 *       [20]     space          (0..2)
 *       [21]     seq            (0..255)
 *       [22..23] CRC16-CCITT LE (init 0xFFFF, poly 0x1021) over bytes [8..21]
 *     DAP2 replaces [11..20] with '2', 21 flag bits in 3 little-endian bytes,
 *     stereo width, left/right delay in tenths of a ms, zero, 'X', '2'.
 *   - AVD1 diagnostics and Wi-Fi status frames (avh_diag.h) are consumed here.
 *   - If ALL checks and bounds pass: writes /run/avh-dap.bin (or $AVH_DAP_CFG_PATH)
 *     via avh_dap_cfg_write() and loops to call real ISC_read() again so funcmng
 *     never sees the private 0xd4 frame.
 *   - PRF1 preference requests (avh_prefs_protocol.h) are forwarded to
 *     avh-prefsd and consumed the same way.
 *   - Any non-matching frame, error (real_rc <= 0), or ch != 1 is returned
 *     immediately and verbatim with exact errno and buffer bytes untouched.
 */
#include "avh_dap_cfg.h"
#include "avh_prefs_socket.h"
#include "avh_volume_socket.h"
#include "avh_diag_linux.h"
#include "avh_funcmng_usb.h"

#if defined(__arm__) && defined(__linux__) && !defined(AVH_DAP_USE_SYSROOT)
typedef void (*avh_sighandler_t)(int);
extern avh_sighandler_t signal(int sig, avh_sighandler_t handler);
#define AVH_SIG_DFL ((avh_sighandler_t)0)
#define AVH_SIGILL  4
#define AVH_SIGABRT 6
#define AVH_SIGBUS  7
#define AVH_SIGFPE  8
#define AVH_SIGSEGV 11
#else
#include <signal.h>
#define AVH_SIG_DFL SIG_DFL
#define AVH_SIGILL  SIGILL
#define AVH_SIGABRT SIGABRT
#define AVH_SIGBUS  SIGBUS
#define AVH_SIGFPE  SIGFPE
#define AVH_SIGSEGV SIGSEGV
#endif

static void avh_crash_write_num(char *buf, size_t *pos, size_t cap, long v) {
    char tmp[24];
    size_t n = 0u;
    if (v < 0) v = 0;
    do {
        tmp[n++] = (char)('0' + (v % 10));
        v /= 10;
    } while (v > 0 && n < sizeof(tmp));
    while (n > 0u && *pos < cap) {
        buf[(*pos)++] = tmp[--n];
    }
}

static void avh_crash_append(const char *path, const char *msg, size_t len, bool do_sync) {
    int fd = open(path, O_WRONLY | O_APPEND | O_NOFOLLOW | O_CLOEXEC, 0600);
    if (fd < 0) return;
    (void)write(fd, msg, len);
    if (do_sync) (void)fsync(fd);
    close(fd);
}

static void avh_funcmng_crash_handler(int sig) {
    struct timespec now = {0, 0};
    (void)clock_gettime(CLOCK_MONOTONIC, &now);
    char msg[64];
    size_t pos = 0u;
    avh_crash_write_num(msg, &pos, sizeof(msg) - 1u, (long)now.tv_sec);
    static const char tag[] = " funcmng_crash sig=";
    for (size_t i = 0u; i < sizeof(tag) - 1u && pos < sizeof(msg) - 1u; ++i) {
        msg[pos++] = tag[i];
    }
    avh_crash_write_num(msg, &pos, sizeof(msg) - 1u, (long)sig);
    if (pos < sizeof(msg)) msg[pos++] = '\n';
    avh_crash_append(AVH_DIAG_LOG, msg, pos, false);
    /* Only append to /data/log/avh-boot.0.txt if flightlog already created it. */
    avh_crash_append("/data/log/avh-boot.0.txt", msg, pos, true);
    (void)signal(sig, AVH_SIG_DFL);
    (void)kill(getpid(), sig);
    _exit(128 + (sig & 0x7f));
}

typedef int (*fn_ISC_read_t)(int ch, void *buf, int len);

AVH_EXPORT int ISC_read(int ch, void *buf, int len);

static avh_spinlock_t              g_isc_lock = 0u;
static _Atomic(fn_ISC_read_t)      g_real_isc_read = NULL;
static void                       *g_isc_handle = NULL;

__attribute__((constructor))
static void avh_isc_bridge_ctor(void) {
    avh_strip_ld_preload("libavh_isc_bridge.so");
    if (access(AVH_FUNCMNG_BYPASS_PATH, F_OK) != 0) {
        (void)signal(AVH_SIGSEGV, avh_funcmng_crash_handler);
        (void)signal(AVH_SIGBUS,  avh_funcmng_crash_handler);
        (void)signal(AVH_SIGILL,  avh_funcmng_crash_handler);
        (void)signal(AVH_SIGABRT, avh_funcmng_crash_handler);
        (void)signal(AVH_SIGFPE,  avh_funcmng_crash_handler);
    }
}

static fn_ISC_read_t ensure_isc_read(void) {
    fn_ISC_read_t fn = atomic_load_explicit(&g_real_isc_read, memory_order_acquire);
    if (AVH_LIKELY(fn != NULL)) {
        return fn;
    }

    int saved_errno = errno;
    avh_spin_lock(&g_isc_lock);
    fn = atomic_load_explicit(&g_real_isc_read, memory_order_relaxed);
    if (!fn) {
        const void *self_ptr = (const void *)(uintptr_t)&ISC_read;
        void *p = dlsym(RTLD_NEXT, "ISC_read");
        if (!p || p == self_ptr) {
            if (!g_isc_handle) {
                g_isc_handle = dlopen("libisc.so", RTLD_LAZY | RTLD_NOLOAD);
                if (!g_isc_handle) {
                    g_isc_handle = dlopen("libisc.so", RTLD_LAZY | RTLD_LOCAL);
                }
            }
            if (g_isc_handle) {
                p = dlsym(g_isc_handle, "ISC_read");
            }
        }
        if (p && p != self_ptr) {
            fn = (fn_ISC_read_t)(uintptr_t)p;
            atomic_store_explicit(&g_real_isc_read, fn, memory_order_release);
        }
    }
    avh_spin_unlock(&g_isc_lock);
    errno = saved_errno;
    return fn;
}

static uint16_t crc16_ccitt(const uint8_t *data, size_t len) {
    uint16_t crc = 0xFFFFu;
    for (size_t i = 0u; i < len; ++i) {
        crc ^= (uint16_t)((uint16_t)data[i] << 8);
        for (int b = 0; b < 8; ++b) {
            if (crc & 0x8000u) {
                crc = (uint16_t)((crc << 1) ^ 0x1021u);
            } else {
                crc = (uint16_t)(crc << 1);
            }
        }
    }
    return crc;
}

static bool parse_dap_frame(const uint8_t *p, avh_dap_cfg_t *out_cfg) {
    static const uint8_t HDR[8] = { 0x5au, 0xa5u, 0x00u, 0x00u, 0xd4u, 0x00u, 0x18u, 0x00u };
    if (memcmp(p, HDR, sizeof(HDR)) != 0) {
        return false;
    }
    if (p[8] != (uint8_t)'D' || p[9] != (uint8_t)'A' ||
        p[10] != (uint8_t)'P' || (p[11] != '1' && p[11] != '2')) {
        return false;
    }

    uint16_t calc_crc = crc16_ccitt(p + 8u, 14u);
    uint16_t rx_crc   = (uint16_t)p[22] | (uint16_t)((uint16_t)p[23] << 8);
    if (calc_crc != rx_crc) {
        return false;
    }

    *out_cfg = (avh_dap_cfg_t){0};
    if (p[11] == '2') {
        /* DAP2 keeps the 24-byte ISC envelope, sequence and CRC. Payload
         * 12..14 is the little-endian Material packed settings word. */
        if ((p[14] & 0xe0) || p[18] || p[19] != 'X' || p[20] != '2') return false;
        uint32_t bits = p[12] | (uint32_t)p[13] << 8 | (uint32_t)p[14] << 16;
        out_cfg->enabled = bits & 1;
        out_cfg->profile = (bits >> 1) & 7;
        out_cfg->ieq = (bits >> 4) & 7;
        out_cfg->dialogue = (bits >> 7) & 3;
        out_cfg->bass_enhancer = (bits >> 9) & 1;
        out_cfg->volume_leveler = (bits >> 10) & 1;
        out_cfg->virtualizer = (bits >> 11) & 3;
        out_cfg->space = (bits >> 13) & 3;
        out_cfg->music_hp = (bits >> 15) & 15;
        out_cfg->music_filter = (bits >> 19) & 3;
        out_cfg->stereo_width = p[15];
        out_cfg->delay_l = p[16];
        out_cfg->delay_r = p[17];
        return out_cfg->profile <= 5 && out_cfg->ieq <= 5 &&
               out_cfg->virtualizer <= 2 && out_cfg->space <= 2 &&
               p[15] >= 50 && p[15] <= 150 && avh_dap_music_valid(out_cfg);
    }

    uint8_t enabled        = p[12];
    uint8_t profile        = p[13];
    uint8_t ieq            = p[14];
    uint8_t dialogue       = p[15];
    uint8_t bass_enhancer  = p[16];
    uint8_t volume_leveler = p[17];
    uint8_t virtualizer    = p[18];
    uint8_t stereo_width   = p[19];
    uint8_t space          = p[20];
    /* p[21] is seq (0..255), always in range. */

    if (enabled > 1u ||
        profile > 5u ||
        ieq > 5u ||
        dialogue > 3u ||
        bass_enhancer > 1u ||
        volume_leveler > 1u ||
        virtualizer > 2u ||
        stereo_width < 50u || stereo_width > 150u ||
        space > 2u) {
        return false;
    }

    out_cfg->enabled        = enabled;
    out_cfg->profile        = profile;
    out_cfg->ieq            = ieq;
    out_cfg->dialogue       = dialogue;
    out_cfg->bass_enhancer  = bass_enhancer;
    out_cfg->volume_leveler = volume_leveler;
    out_cfg->virtualizer    = virtualizer;
    out_cfg->stereo_width   = stereo_width;
    out_cfg->space          = space;
    return true;
}

AVH_EXPORT int ISC_read(int ch, void *buf, int len) {
    fn_ISC_read_t real_read = ensure_isc_read();
    if (AVH_UNLIKELY(!real_read)) {
        errno = ENOSYS;
        return -1;
    }

    for (;;) {
        int real_rc = real_read(ch, buf, len);
        if (ch != 1 || real_rc < 24 || !buf || len < 24) {
            return real_rc;
        }

        /* Private frames never reach the factory dispatcher, even on CRC errors. */
        static const uint8_t vol_head[] = {0x5a,0xa5,0,0,0xd4,0,24,0,'V','O','L','1'};
        if (real_rc == 24 && !memcmp(buf, vol_head, sizeof vol_head)) {
            int saved = errno;
            const uint8_t *p = (const uint8_t *)buf + 8;
            if (vol_request(p)) volume_forward(p);
            errno = saved;
            continue;
        }

        if (real_rc <= len && prefs_frame((const uint8_t *)buf, real_rc)) {
            int saved = errno;
            prefs_forward((const uint8_t *)buf + 8, real_rc - 8);
            errno = saved;
            continue;
        }

        static const uint8_t diag_head[] = {0x5a,0xa5,0,0,0xd4,0,24,0,'A','V','D','1'};
        if (real_rc == 24 && real_rc <= len && !memcmp(buf, diag_head, sizeof diag_head)) {
            int saved = errno;
            fn_ISC_write_t send = (fn_ISC_write_t)(uintptr_t)dlsym(
                g_isc_handle ? g_isc_handle : RTLD_DEFAULT, "ISC_write");
            diag_handle((const uint8_t *)buf + 8, send);
            errno = saved;
            continue;
        }

        avh_dap_cfg_t cfg;
        if (!parse_dap_frame((const uint8_t *)buf, &cfg)) {
            return real_rc;
        }

        int saved_errno = errno;
        (void)avh_dap_cfg_write(&cfg);
        errno = saved_errno;
    }
}
