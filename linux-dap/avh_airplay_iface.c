/*
 * avh_airplay_iface.c - Optional ARMv7 glibc-2.19 LD_PRELOAD interface selector
 *                       for Pioneer airplayclient / libAirPlay.so
 *                       (libavh_airplay_iface.so).
 *
 * Audit findings (AVH-Z5190BT 8.11 usr/bin/airplayclient + usr/lib/libAirPlay.so):
 *   - Neither airplayclient nor libAirPlay.so hardcodes "usb0" (only funcmng
 *     brings up usb0 on USB NCM attach).
 *   - By default, APAdvertiserCreate initializes interfaceIndex = 0
 *     (kDNSServiceInterfaceIndexAny = advertise on all interfaces).
 *   - libAirPlay.so implements AirPlayReceiverServerSetProperty(server, flags,
 *     CFSTR("interfaceName"), qualifier, cfIfName), which calls
 *     if_nametoindex(ifName) -> APAdvertiserSetProperty(advertiser,
 *     kAPAdvertiserProperty_InterfaceIndex, num).
 *
 * Behavior:
 *   - Constructor strips libavh_airplay_iface.so from LD_PRELOAD so child
 *     processes (e.g. /etc/init.d/mdns restart) never inherit this shim.
 *   - If /tmp/avh-bypass exists OR /run/avh-carplay-iface does NOT exist:
 *     100% pass-through (wired USB CarPlay is completely untouched).
 *   - When /run/avh-carplay-iface exists and names an active interface (e.g.
 *     "wlan0", verified via if_nametoindex() != 0):
 *       * On AirPlayReceiverServerControl(server, ..., CFSTR("startServer"), ...),
 *         calls AirPlayReceiverServerSetProperty(server, 0, "interfaceName",
 *         NULL, iface) right before forwarding startServer so Bonjour/mDNS
 *         advertisement binds cleanly to that interface.
 *       * On AirPlayReceiverServerSetProperty(server, ..., CFSTR("interfaceName"),
 *         ..., val), substitutes the configured interface name.
 */
#include "avh_dap_sys.h"

#ifndef AVH_AIRPLAY_BYPASS_PATH
#define AVH_AIRPLAY_BYPASS_PATH "/tmp/avh-bypass"
#endif

#ifndef AVH_CARPLAY_IFACE_PATH
#define AVH_CARPLAY_IFACE_PATH "/run/avh-carplay-iface"
#endif

#define AVH_CF_UTF8_ENCODING 0x08000100u

#if defined(__arm__) && defined(__linux__) && !defined(AVH_DAP_USE_SYSROOT)
extern unsigned int if_nametoindex(const char *ifname);
#else
#include <net/if.h>
#endif

typedef int (*fn_server_control_t)(void *inServer,
                                   uint32_t inFlags,
                                   const void *inCommand,
                                   const void *inQualifier,
                                   const void *inParams,
                                   void *outResponse);

typedef int (*fn_server_set_prop_t)(void *inServer,
                                    uint32_t inFlags,
                                    const void *inProperty,
                                    const void *inQualifier,
                                    const void *inValue);

typedef void *(*fn_cf_str_create_t)(const void *alloc,
                                    const char *cStr,
                                    uint32_t encoding);
typedef char *(*fn_cf_get_cstr_t)(const void *inObj,
                                  char *inBuf,
                                  size_t inMaxLen);
typedef void  (*fn_cf_release_t)(const void *cf);

AVH_EXPORT int AirPlayReceiverServerControl(void *inServer,
                                            uint32_t inFlags,
                                            const void *inCommand,
                                            const void *inQualifier,
                                            const void *inParams,
                                            void *outResponse);

AVH_EXPORT int AirPlayReceiverServerSetProperty(void *inServer,
                                                uint32_t inFlags,
                                                const void *inProperty,
                                                const void *inQualifier,
                                                const void *inValue);

static avh_spinlock_t g_ap_lock       = 0u;
static void          *g_airplay_handle = NULL;

static _Atomic(fn_server_control_t)  g_real_control  = NULL;
static _Atomic(fn_server_set_prop_t) g_real_set_prop = NULL;
static _Atomic(fn_cf_str_create_t)   g_cf_str_create = NULL;
static _Atomic(fn_cf_get_cstr_t)     g_cf_get_cstr   = NULL;
static _Atomic(fn_cf_release_t)      g_cf_release    = NULL;

__attribute__((constructor))
static void avh_airplay_iface_ctor(void) {
    avh_strip_ld_preload("libavh_airplay_iface.so");
}

static void *resolve_airplay_sym(const char *name, const void *self_ptr) {
    void *p = dlsym(RTLD_NEXT, name);
    if (p && p != self_ptr) {
        return p;
    }
    if (!g_airplay_handle) {
        g_airplay_handle = dlopen("libAirPlay.so", RTLD_LAZY | RTLD_NOLOAD);
        if (!g_airplay_handle) {
            g_airplay_handle = dlopen("libAirPlay.so", RTLD_LAZY | RTLD_LOCAL);
        }
    }
    if (g_airplay_handle) {
        p = dlsym(g_airplay_handle, name);
        if (p && p != self_ptr) {
            return p;
        }
    }
    return NULL;
}

static void ensure_airplay_syms(void) {
    if (AVH_LIKELY(atomic_load_explicit(&g_real_control, memory_order_acquire) != NULL &&
                   atomic_load_explicit(&g_real_set_prop, memory_order_acquire) != NULL)) {
        return;
    }

    int saved_errno = errno;
    avh_spin_lock(&g_ap_lock);

    if (!atomic_load_explicit(&g_real_control, memory_order_relaxed)) {
        void *p = resolve_airplay_sym("AirPlayReceiverServerControl",
                                      (const void *)(uintptr_t)&AirPlayReceiverServerControl);
        if (p) {
            atomic_store_explicit(&g_real_control,
                                  (fn_server_control_t)(uintptr_t)p,
                                  memory_order_release);
        }
    }
    if (!atomic_load_explicit(&g_real_set_prop, memory_order_relaxed)) {
        void *p = resolve_airplay_sym("AirPlayReceiverServerSetProperty",
                                      (const void *)(uintptr_t)&AirPlayReceiverServerSetProperty);
        if (p) {
            atomic_store_explicit(&g_real_set_prop,
                                  (fn_server_set_prop_t)(uintptr_t)p,
                                  memory_order_release);
        }
    }
    if (!atomic_load_explicit(&g_cf_str_create, memory_order_relaxed)) {
        void *p = dlsym(RTLD_DEFAULT, "CFStringCreateWithCString");
        if (p) {
            atomic_store_explicit(&g_cf_str_create,
                                  (fn_cf_str_create_t)(uintptr_t)p,
                                  memory_order_release);
        }
    }
    if (!atomic_load_explicit(&g_cf_get_cstr, memory_order_relaxed)) {
        void *p = dlsym(RTLD_DEFAULT, "CFGetCString");
        if (p) {
            atomic_store_explicit(&g_cf_get_cstr,
                                  (fn_cf_get_cstr_t)(uintptr_t)p,
                                  memory_order_release);
        }
    }
    if (!atomic_load_explicit(&g_cf_release, memory_order_relaxed)) {
        void *p = dlsym(RTLD_DEFAULT, "CFRelease");
        if (p) {
            atomic_store_explicit(&g_cf_release,
                                  (fn_cf_release_t)(uintptr_t)p,
                                  memory_order_release);
        }
    }

    avh_spin_unlock(&g_ap_lock);
    errno = saved_errno;
}

static bool is_valid_ifname_char(char c) {
    return (c >= 'a' && c <= 'z') ||
           (c >= 'A' && c <= 'Z') ||
           (c >= '0' && c <= '9') ||
           c == '_' || c == '-' || c == '.';
}

/*
 * Read interface name from AVH_CARPLAY_IFACE_PATH when bypass is inactive.
 * Returns true only if the file exists, contains a valid non-empty interface
 * name (<= 15 chars), and if_nametoindex(out) != 0.
 */
static bool read_active_override_iface(char out[16]) {
    if (access(AVH_AIRPLAY_BYPASS_PATH, F_OK) == 0) {
        return false;
    }

    int saved_errno = errno;
    int fd = open(AVH_CARPLAY_IFACE_PATH, O_RDONLY | O_CLOEXEC);
    if (fd < 0) {
        errno = saved_errno;
        return false;
    }

    char raw[32];
    long n = read(fd, raw, sizeof(raw) - 1u);
    (void)close(fd);
    errno = saved_errno;

    if (n <= 0) {
        return false;
    }
    raw[n] = '\0';

    size_t start = 0u;
    while (raw[start] == ' ' || raw[start] == '\t') {
        ++start;
    }

    size_t len = 0u;
    while (start + len < (size_t)n) {
        char c = raw[start + len];
        if (c == '\n' || c == '\r' || c == ' ' || c == '\t' || c == '\0') {
            break;
        }
        if (!is_valid_ifname_char(c) || len >= 15u) {
            return false;
        }
        out[len++] = c;
    }
    if (len == 0u) {
        return false;
    }
    out[len] = '\0';

    if (if_nametoindex(out) == 0u) {
        return false;
    }
    return true;
}

static bool cf_equals_cstr(const void *obj, const char *expected) {
    if (!obj || !expected) return false;
    fn_cf_get_cstr_t get_cstr = atomic_load_explicit(&g_cf_get_cstr, memory_order_acquire);
    if (!get_cstr) return false;

    char buf[32];
    buf[0] = '\0';
    (void)get_cstr(obj, buf, sizeof(buf));
    buf[sizeof(buf) - 1u] = '\0';
    return strcmp(buf, expected) == 0;
}

AVH_EXPORT int AirPlayReceiverServerSetProperty(void *inServer,
                                                uint32_t inFlags,
                                                const void *inProperty,
                                                const void *inQualifier,
                                                const void *inValue) {
    ensure_airplay_syms();
    fn_server_set_prop_t real_set =
        atomic_load_explicit(&g_real_set_prop, memory_order_acquire);
    if (AVH_UNLIKELY(!real_set)) {
        return -6705; /* kNotPreparedErr / fallback error */
    }

    char iface[16];
    if (inServer &&
        cf_equals_cstr(inProperty, "interfaceName") &&
        read_active_override_iface(iface)) {
        fn_cf_str_create_t cf_create =
            atomic_load_explicit(&g_cf_str_create, memory_order_acquire);
        fn_cf_release_t cf_release =
            atomic_load_explicit(&g_cf_release, memory_order_acquire);
        if (cf_create && cf_release) {
            void *cf_iface = cf_create(NULL, iface, AVH_CF_UTF8_ENCODING);
            if (cf_iface) {
                int rc = real_set(inServer, inFlags, inProperty, inQualifier, cf_iface);
                cf_release(cf_iface);
                return rc;
            }
        }
    }

    return real_set(inServer, inFlags, inProperty, inQualifier, inValue);
}

AVH_EXPORT int AirPlayReceiverServerControl(void *inServer,
                                            uint32_t inFlags,
                                            const void *inCommand,
                                            const void *inQualifier,
                                            const void *inParams,
                                            void *outResponse) {
    ensure_airplay_syms();
    fn_server_control_t real_ctrl =
        atomic_load_explicit(&g_real_control, memory_order_acquire);
    if (AVH_UNLIKELY(!real_ctrl)) {
        return -6705;
    }

    char iface[16];
    if (inServer &&
        cf_equals_cstr(inCommand, "startServer") &&
        read_active_override_iface(iface)) {
        fn_server_set_prop_t real_set =
            atomic_load_explicit(&g_real_set_prop, memory_order_acquire);
        fn_cf_str_create_t cf_create =
            atomic_load_explicit(&g_cf_str_create, memory_order_acquire);
        fn_cf_release_t cf_release =
            atomic_load_explicit(&g_cf_release, memory_order_acquire);
        if (real_set && cf_create && cf_release) {
            void *cf_key   = cf_create(NULL, "interfaceName", AVH_CF_UTF8_ENCODING);
            void *cf_iface = cf_create(NULL, iface, AVH_CF_UTF8_ENCODING);
            if (cf_key && cf_iface) {
                (void)real_set(inServer, 0u, cf_key, NULL, cf_iface);
            }
            if (cf_iface) cf_release(cf_iface);
            if (cf_key)   cf_release(cf_key);
        }
    }

    return real_ctrl(inServer, inFlags, inCommand, inQualifier, inParams, outResponse);
}
