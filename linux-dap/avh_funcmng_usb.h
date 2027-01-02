/*
 * avh_funcmng_usb.h - USB udev/libusb filter and virtual AOA port mapper for
 *                     Pioneer's funcmng process (compiled into libavh_isc_bridge.so).
 *
 * Verified from stock AVH-Z5190BT 8.11 usr/bin/funcmng:
 *   - media_detect_thread() receives hotplug devices from udev_monitor_receive_device()
 *     and computes USB port = atoi(udev_device_get_sysattr_value(dev, "busnum")) - 1
 *     (or via udev_device_get_sysname(dev) "1-1" -> 0, "2-1" -> 1 on remove).
 *   - is_valid_port(port) accepts only port 0 (bus 1) and port 1 (bus 2) unless
 *     /proc/piohub == "hubon".
 *   - is_target_device(port, vid, pid, dev) matches libusb_get_bus_number(dev) == port + 1
 *     and libusb_get_port_numbers(dev, ports, 7) == 1 && ports[0] == 1.
 *   - Any unrecognized physical USB device (like the AIC8800D80 Wi-Fi adapter in
 *     storage 1111:1111, loader a69c:8d80, or WLAN a69c:8d81 mode) triggers
 *     default_process_usb_event() -> "Unknown USB device detected" -> Pioneer
 *     "Incompatible USB" popup on Part 0 and occupies USB port 0.
 *   - Any virtual Android Auto phone attached via vhci-hcd enumerates on bus >= 3
 *     (port >= 2), fails is_valid_port(), and never establishes AAP or launches
 *     aap_manager on physical hardware.
 *
 * Behavior:
 *   - Honors /tmp/avh-bypass (or AVH_FUNCMNG_BYPASS_PATH): 100% pass-through.
 *   - Hides AIC8800D80 USB Wi-Fi adapter (1111:1111, a69c:*, plus its block/scsi
 *     children and remove events) from funcmng udev + libusb so Pioneer never
 *     reports "Incompatible USB" or marks the USB port occupied.
 *   - Maps vhci-hcd virtual AOA phones (bus >= 3, 18d1:2d00..=2d05) onto a valid
 *     funcmng USB port (port 0 / bus 1 / "1-1" by default, or port 1 / bus 2 /
 *     "2-1" if a non-Wi-Fi real USB device is currently present on bus 1),
 *     consistently across add, change, libusb match, and remove.
 *   - Leaves all real USB flash drives, wired iPhones, wired Android phones,
 *     and non-AOA virtual devices 100% untouched.
 */
#ifndef AVH_FUNCMNG_USB_H
#define AVH_FUNCMNG_USB_H

#include "avh_dap_sys.h"

#ifndef AVH_FUNCMNG_BYPASS_PATH
#define AVH_FUNCMNG_BYPASS_PATH "/tmp/avh-bypass"
#endif

#define AVH_FM_AOA_VID          0x18d1u
#define AVH_FM_AOA_PID_MIN      0x2d00u
#define AVH_FM_AOA_PID_MAX      0x2d05u
#define AVH_FM_WIFI_CACHE_SLOTS 4u
#define AVH_FM_AOA_CACHE_SLOTS  4u
#define AVH_FM_PATH_MAX         256u

struct udev_monitor;
struct udev_device;
struct libusb_device;

struct avh_fm_usb_desc {
    uint8_t  bLength;
    uint8_t  bDescriptorType;
    uint16_t bcdUSB;
    uint8_t  bDeviceClass;
    uint8_t  bDeviceSubClass;
    uint8_t  bDeviceProtocol;
    uint8_t  bMaxPacketSize0;
    uint16_t idVendor;
    uint16_t idProduct;
    uint16_t bcdDevice;
    uint8_t  iManufacturer;
    uint8_t  iProduct;
    uint8_t  iSerialNumber;
    uint8_t  bNumConfigurations;
};

_Static_assert(sizeof(struct avh_fm_usb_desc) == 18u,
               "avh_fm_usb_desc must be 18 bytes");

typedef struct udev_device *(*fn_udev_recv_t)(struct udev_monitor *mon);
typedef struct udev_device *(*fn_udev_unref_t)(struct udev_device *dev);
typedef struct udev_device *(*fn_udev_parent_t)(struct udev_device *dev,
                                                const char *subsystem,
                                                const char *devtype);
typedef const char *(*fn_udev_sysattr_t)(struct udev_device *dev, const char *attr);
typedef const char *(*fn_udev_prop_t)(struct udev_device *dev, const char *key);
typedef const char *(*fn_udev_str_t)(struct udev_device *dev);

typedef uint8_t (*fn_fm_bus_num_t)(struct libusb_device *dev);
typedef int     (*fn_fm_port_nums_t)(struct libusb_device *dev,
                                     uint8_t *port_numbers,
                                     int port_numbers_len);
typedef int     (*fn_fm_get_desc_t)(struct libusb_device *dev,
                                    struct avh_fm_usb_desc *desc);

AVH_EXPORT struct udev_device *udev_monitor_receive_device(struct udev_monitor *mon);
AVH_EXPORT const char *udev_device_get_sysattr_value(struct udev_device *dev,
                                                     const char *sysattr);
AVH_EXPORT const char *udev_device_get_sysname(struct udev_device *dev);
AVH_EXPORT uint8_t libusb_get_bus_number(struct libusb_device *dev);
AVH_EXPORT int libusb_get_port_numbers(struct libusb_device *dev,
                                       uint8_t *port_numbers,
                                       int port_numbers_len);

static avh_spinlock_t g_fm_sym_lock   = 0u;
static avh_spinlock_t g_fm_cache_lock = 0u;
static void *g_fm_udev_handle   = NULL;
static void *g_fm_libusb_handle = NULL;

static _Atomic(fn_udev_recv_t)    g_real_udev_recv    = NULL;
static _Atomic(fn_udev_unref_t)   g_real_udev_unref   = NULL;
static _Atomic(fn_udev_parent_t)  g_real_udev_parent  = NULL;
static _Atomic(fn_udev_sysattr_t) g_real_udev_sysattr = NULL;
static _Atomic(fn_udev_prop_t)    g_real_udev_prop    = NULL;
static _Atomic(fn_udev_str_t)     g_real_udev_syspath = NULL;
static _Atomic(fn_udev_str_t)     g_real_udev_sysname = NULL;
static _Atomic(fn_udev_str_t)     g_real_udev_action  = NULL;
static _Atomic(fn_udev_str_t)     g_real_udev_subsys  = NULL;
static _Atomic(fn_udev_str_t)     g_real_udev_devtype = NULL;

static _Atomic(fn_fm_bus_num_t)   g_real_fm_bus_num   = NULL;
static _Atomic(fn_fm_port_nums_t) g_real_fm_port_nums = NULL;
static _Atomic(fn_fm_get_desc_t)  g_real_fm_get_desc  = NULL;

typedef struct {
    uint8_t valid;
    char    path[AVH_FM_PATH_MAX];
} avh_fm_path_slot_t;

typedef struct {
    uint8_t valid;
    uint8_t mapped_bus;
    char    path[AVH_FM_PATH_MAX];
} avh_fm_aoa_slot_t;

static avh_fm_path_slot_t g_fm_wifi_paths[AVH_FM_WIFI_CACHE_SLOTS];
static uint32_t           g_fm_wifi_next = 0u;
static avh_fm_aoa_slot_t  g_fm_aoa_paths[AVH_FM_AOA_CACHE_SLOTS];
static uint32_t           g_fm_aoa_next  = 0u;
/* Non-zero if a non-Wi-Fi real USB device is currently seen on physical bus 1. */
static _Atomic uint8_t    g_fm_bus1_real_busy = 0u;
/* Last bus assigned to an active virtual AOA device (default 1 = USB port 0). */
static _Atomic uint8_t    g_fm_active_aoa_bus = 1u;

static bool avh_fm_bypass(void) {
    return access(AVH_FUNCMNG_BYPASS_PATH, F_OK) == 0;
}

static bool avh_fm_contains(const char *hay, const char *needle) {
    if (!hay || !needle || !needle[0]) return false;
    size_t nlen = strlen(needle);
    for (const char *p = hay; *p != '\0'; ++p) {
        if (*p == needle[0] && strncmp(p, needle, nlen) == 0) {
            return true;
        }
    }
    return false;
}

static bool avh_fm_parse_hex16(const char *s, size_t max_len, uint16_t *out) {
    if (!s || !s[0] || !out) return false;
    uint32_t v = 0u;
    size_t n = 0u;
    while (n < max_len && s[n] != '\0') {
        char c = s[n];
        uint32_t d;
        if (c >= '0' && c <= '9') d = (uint32_t)(c - '0');
        else if (c >= 'a' && c <= 'f') d = (uint32_t)(c - 'a' + 10);
        else if (c >= 'A' && c <= 'F') d = (uint32_t)(c - 'A' + 10);
        else break;
        v = (v << 4) | d;
        if (v > 0xffffu) return false;
        ++n;
    }
    if (n == 0u) return false;
    *out = (uint16_t)v;
    return true;
}

static bool avh_fm_parse_product(const char *prod, uint16_t *vid, uint16_t *pid) {
    if (!prod || !vid || !pid) return false;
    const char *s1 = strchr(prod, '/');
    if (!s1 || s1 == prod) return false;
    if (!avh_fm_parse_hex16(prod, (size_t)(s1 - prod), vid)) return false;
    const char *pstart = s1 + 1;
    const char *s2 = strchr(pstart, '/');
    size_t plen = s2 ? (size_t)(s2 - pstart) : strlen(pstart);
    return plen > 0u && avh_fm_parse_hex16(pstart, plen, pid);
}

static bool avh_fm_is_wifi_ids(uint16_t vid, uint16_t pid) {
    return vid == 0xa69cu || (vid == 0x1111u && pid == 0x1111u);
}

static bool avh_fm_is_aoa_ids(uint16_t vid, uint16_t pid) {
    return vid == AVH_FM_AOA_VID &&
           pid >= AVH_FM_AOA_PID_MIN &&
           pid <= AVH_FM_AOA_PID_MAX;
}

static void *avh_fm_resolve(const char *name, const void *self_ptr,
                            void **handle, const char *soname) {
    void *p = dlsym(RTLD_NEXT, name);
    if (p && p != self_ptr) {
        return p;
    }
    if (!*handle) {
        *handle = dlopen(soname, RTLD_LAZY | RTLD_NOLOAD);
    }
    if (*handle) {
        p = dlsym(*handle, name);
        if (p && p != self_ptr) {
            return p;
        }
    }
    return NULL;
}

static void avh_fm_ensure_udev_syms(void) {
    if (AVH_LIKELY(atomic_load_explicit(&g_real_udev_sysattr, memory_order_acquire) != NULL &&
                   atomic_load_explicit(&g_real_udev_recv, memory_order_acquire) != NULL)) {
        return;
    }
    int saved = errno;
    avh_spin_lock(&g_fm_sym_lock);
#define FM_LOAD_UDEV(slot, type, sym, selfp)                                             \
    do {                                                                                 \
        if (!atomic_load_explicit(&(slot), memory_order_relaxed)) {                      \
            void *p_ = avh_fm_resolve((sym), (selfp), &g_fm_udev_handle, "libudev.so.1");\
            if (p_) {                                                                    \
                atomic_store_explicit(&(slot), (type)(uintptr_t)p_, memory_order_release);\
            }                                                                            \
        }                                                                                \
    } while (0)

    FM_LOAD_UDEV(g_real_udev_recv, fn_udev_recv_t, "udev_monitor_receive_device",
                 (const void *)(uintptr_t)&udev_monitor_receive_device);
    FM_LOAD_UDEV(g_real_udev_unref, fn_udev_unref_t, "udev_device_unref", NULL);
    FM_LOAD_UDEV(g_real_udev_parent, fn_udev_parent_t,
                 "udev_device_get_parent_with_subsystem_devtype", NULL);
    FM_LOAD_UDEV(g_real_udev_sysattr, fn_udev_sysattr_t, "udev_device_get_sysattr_value",
                 (const void *)(uintptr_t)&udev_device_get_sysattr_value);
    FM_LOAD_UDEV(g_real_udev_prop, fn_udev_prop_t, "udev_device_get_property_value", NULL);
    FM_LOAD_UDEV(g_real_udev_syspath, fn_udev_str_t, "udev_device_get_syspath", NULL);
    FM_LOAD_UDEV(g_real_udev_sysname, fn_udev_str_t, "udev_device_get_sysname",
                 (const void *)(uintptr_t)&udev_device_get_sysname);
    FM_LOAD_UDEV(g_real_udev_action, fn_udev_str_t, "udev_device_get_action", NULL);
    FM_LOAD_UDEV(g_real_udev_subsys, fn_udev_str_t, "udev_device_get_subsystem", NULL);
    FM_LOAD_UDEV(g_real_udev_devtype, fn_udev_str_t, "udev_device_get_devtype", NULL);
#undef FM_LOAD_UDEV
    avh_spin_unlock(&g_fm_sym_lock);
    errno = saved;
}

static void avh_fm_ensure_libusb_syms(void) {
    if (AVH_LIKELY(atomic_load_explicit(&g_real_fm_bus_num, memory_order_acquire) != NULL &&
                   atomic_load_explicit(&g_real_fm_get_desc, memory_order_acquire) != NULL)) {
        return;
    }
    int saved = errno;
    avh_spin_lock(&g_fm_sym_lock);
#define FM_LOAD_USB(slot, type, sym, selfp)                                                  \
    do {                                                                                     \
        if (!atomic_load_explicit(&(slot), memory_order_relaxed)) {                          \
            void *p_ = avh_fm_resolve((sym), (selfp), &g_fm_libusb_handle, "libusb-1.0.so.0");\
            if (p_) {                                                                        \
                atomic_store_explicit(&(slot), (type)(uintptr_t)p_, memory_order_release);   \
            }                                                                                \
        }                                                                                    \
    } while (0)

    FM_LOAD_USB(g_real_fm_bus_num, fn_fm_bus_num_t, "libusb_get_bus_number",
                (const void *)(uintptr_t)&libusb_get_bus_number);
    FM_LOAD_USB(g_real_fm_port_nums, fn_fm_port_nums_t, "libusb_get_port_numbers",
                (const void *)(uintptr_t)&libusb_get_port_numbers);
    FM_LOAD_USB(g_real_fm_get_desc, fn_fm_get_desc_t, "libusb_get_device_descriptor", NULL);
#undef FM_LOAD_USB
    avh_spin_unlock(&g_fm_sym_lock);
    errno = saved;
}

static bool avh_fm_path_matches_prefix(const char *path, const char *prefix) {
    size_t plen = strlen(prefix);
    if (plen == 0u) return false;
    return strncmp(path, prefix, plen) == 0 &&
           (path[plen] == '\0' || path[plen] == '/');
}

static void avh_fm_wifi_cache_add(const char *syspath) {
    if (!syspath || !syspath[0]) return;
    size_t len = strlen(syspath);
    if (len >= AVH_FM_PATH_MAX) return;
    avh_spin_lock(&g_fm_cache_lock);
    for (uint32_t i = 0u; i < AVH_FM_WIFI_CACHE_SLOTS; ++i) {
        if (g_fm_wifi_paths[i].valid && strcmp(g_fm_wifi_paths[i].path, syspath) == 0) {
            avh_spin_unlock(&g_fm_cache_lock);
            return;
        }
    }
    uint32_t slot = g_fm_wifi_next++ % AVH_FM_WIFI_CACHE_SLOTS;
    memcpy(g_fm_wifi_paths[slot].path, syspath, len + 1u);
    g_fm_wifi_paths[slot].valid = 1u;
    avh_spin_unlock(&g_fm_cache_lock);
}

static void avh_fm_wifi_cache_evict(const char *syspath) {
    if (!syspath || !syspath[0]) return;
    avh_spin_lock(&g_fm_cache_lock);
    for (uint32_t i = 0u; i < AVH_FM_WIFI_CACHE_SLOTS; ++i) {
        if (g_fm_wifi_paths[i].valid && strcmp(g_fm_wifi_paths[i].path, syspath) == 0) {
            g_fm_wifi_paths[i].valid = 0u;
        }
    }
    avh_spin_unlock(&g_fm_cache_lock);
}

static bool avh_fm_wifi_cache_hit(const char *syspath) {
    if (!syspath || !syspath[0]) return false;
    bool hit = false;
    avh_spin_lock(&g_fm_cache_lock);
    for (uint32_t i = 0u; i < AVH_FM_WIFI_CACHE_SLOTS; ++i) {
        if (g_fm_wifi_paths[i].valid &&
            avh_fm_path_matches_prefix(syspath, g_fm_wifi_paths[i].path)) {
            hit = true;
            break;
        }
    }
    avh_spin_unlock(&g_fm_cache_lock);
    return hit;
}

static uint8_t avh_fm_aoa_cache_assign(const char *syspath) {
    uint8_t chosen = atomic_load_explicit(&g_fm_bus1_real_busy, memory_order_acquire) ? 2u : 1u;
    if (!syspath || !syspath[0]) {
        atomic_store_explicit(&g_fm_active_aoa_bus, chosen, memory_order_release);
        return chosen;
    }
    size_t len = strlen(syspath);
    if (len >= AVH_FM_PATH_MAX) {
        atomic_store_explicit(&g_fm_active_aoa_bus, chosen, memory_order_release);
        return chosen;
    }
    avh_spin_lock(&g_fm_cache_lock);
    for (uint32_t i = 0u; i < AVH_FM_AOA_CACHE_SLOTS; ++i) {
        if (g_fm_aoa_paths[i].valid && strcmp(g_fm_aoa_paths[i].path, syspath) == 0) {
            uint8_t bus = g_fm_aoa_paths[i].mapped_bus;
            avh_spin_unlock(&g_fm_cache_lock);
            atomic_store_explicit(&g_fm_active_aoa_bus, bus, memory_order_release);
            return bus;
        }
    }
    uint32_t slot = g_fm_aoa_next++ % AVH_FM_AOA_CACHE_SLOTS;
    memcpy(g_fm_aoa_paths[slot].path, syspath, len + 1u);
    g_fm_aoa_paths[slot].mapped_bus = chosen;
    g_fm_aoa_paths[slot].valid = 1u;
    avh_spin_unlock(&g_fm_cache_lock);
    atomic_store_explicit(&g_fm_active_aoa_bus, chosen, memory_order_release);
    return chosen;
}

static uint8_t avh_fm_aoa_cache_lookup(const char *syspath) {
    if (!syspath || !syspath[0]) return 0u;
    uint8_t bus = 0u;
    avh_spin_lock(&g_fm_cache_lock);
    for (uint32_t i = 0u; i < AVH_FM_AOA_CACHE_SLOTS; ++i) {
        if (g_fm_aoa_paths[i].valid &&
            avh_fm_path_matches_prefix(syspath, g_fm_aoa_paths[i].path)) {
            bus = g_fm_aoa_paths[i].mapped_bus;
            break;
        }
    }
    avh_spin_unlock(&g_fm_cache_lock);
    return bus;
}

static struct udev_device *avh_fm_usb_dev_node(struct udev_device *dev) {
    if (!dev) return NULL;
    fn_udev_str_t get_sub = atomic_load_explicit(&g_real_udev_subsys, memory_order_acquire);
    fn_udev_str_t get_dt  = atomic_load_explicit(&g_real_udev_devtype, memory_order_acquire);
    if (get_sub && get_dt) {
        const char *sub = get_sub(dev);
        const char *dt  = get_dt(dev);
        if (sub && dt && strcmp(sub, "usb") == 0 && strcmp(dt, "usb_device") == 0) {
            return dev;
        }
    }
    fn_udev_parent_t get_parent = atomic_load_explicit(&g_real_udev_parent, memory_order_acquire);
    return get_parent ? get_parent(dev, "usb", "usb_device") : NULL;
}

static bool avh_fm_read_udev_ids(struct udev_device *usb, uint16_t *vid, uint16_t *pid) {
    if (!usb) return false;
    fn_udev_sysattr_t get_attr = atomic_load_explicit(&g_real_udev_sysattr, memory_order_acquire);
    if (get_attr) {
        const char *sv = get_attr(usb, "idVendor");
        const char *sp = get_attr(usb, "idProduct");
        if (sv && sp &&
            avh_fm_parse_hex16(sv, 8u, vid) &&
            avh_fm_parse_hex16(sp, 8u, pid)) {
            return true;
        }
    }
    fn_udev_prop_t get_prop = atomic_load_explicit(&g_real_udev_prop, memory_order_acquire);
    if (get_prop) {
        const char *prod = get_prop(usb, "PRODUCT");
        if (prod && avh_fm_parse_product(prod, vid, pid)) {
            return true;
        }
        const char *pv = get_prop(usb, "ID_VENDOR_ID");
        const char *pp = get_prop(usb, "ID_MODEL_ID");
        if (pv && pp &&
            avh_fm_parse_hex16(pv, 8u, vid) &&
            avh_fm_parse_hex16(pp, 8u, pid)) {
            return true;
        }
    }
    return false;
}

static long avh_fm_read_raw_busnum(struct udev_device *usb) {
    if (!usb) return -1;
    fn_udev_sysattr_t get_attr = atomic_load_explicit(&g_real_udev_sysattr, memory_order_acquire);
    if (get_attr) {
        const char *b = get_attr(usb, "busnum");
        if (b && b[0]) {
            return strtol(b, NULL, 10);
        }
    }
    fn_udev_prop_t get_prop = atomic_load_explicit(&g_real_udev_prop, memory_order_acquire);
    if (get_prop) {
        const char *b = get_prop(usb, "BUSNUM");
        if (b && b[0]) {
            return strtol(b, NULL, 10);
        }
    }
    return -1;
}

static void avh_fm_note_usb(const char *action, uint16_t vid, uint16_t pid, long bus) {
#ifdef AVH_DIAG_LOG
    struct timespec now = {0, 0};
    (void)clock_gettime(CLOCK_MONOTONIC, &now);
    char line[128];
    int n = snprintf(line, sizeof(line),
                     "%ld funcmng_usb action=%s vid=%04x pid=%04x bus=%ld\n",
                     (long)now.tv_sec, action, (unsigned)vid, (unsigned)pid,
                     bus >= 0 ? bus : 0L);
    if (n > 0 && (size_t)n < sizeof(line)) {
        diag_append(line, (size_t)n);
    }
#else
    (void)action; (void)vid; (void)pid; (void)bus;
#endif
}

static bool avh_fm_udev_is_wifi(struct udev_device *dev, bool update_cache) {
    if (!dev) return false;
    fn_udev_str_t get_path = atomic_load_explicit(&g_real_udev_syspath, memory_order_acquire);
    fn_udev_str_t get_act  = atomic_load_explicit(&g_real_udev_action, memory_order_acquire);
    struct udev_device *usb = avh_fm_usb_dev_node(dev);
    const char *usb_path = (usb && get_path) ? get_path(usb) : NULL;
    const char *dev_path = get_path ? get_path(dev) : NULL;
    const char *act      = get_act ? get_act(dev) : NULL;

    uint16_t vid = 0u, pid = 0u;
    if (usb && avh_fm_read_udev_ids(usb, &vid, &pid)) {
        if (avh_fm_is_wifi_ids(vid, pid)) {
            if (update_cache && usb_path) {
                avh_fm_wifi_cache_add(usb_path);
            }
            return true;
        }
        /* Non-Wi-Fi USB device on this exact syspath replaces any old Wi-Fi entry. */
        if (update_cache && usb == dev && usb_path && act && strcmp(act, "add") == 0) {
            avh_fm_wifi_cache_evict(usb_path);
        }
        return false;
    }

    if (usb_path && avh_fm_wifi_cache_hit(usb_path)) return true;
    if (dev_path && avh_fm_wifi_cache_hit(dev_path)) return true;
    return false;
}

/* Returns mapped bus (1 or 2) if dev is a vhci-hcd virtual AOA phone, else 0. */
static uint8_t avh_fm_udev_virtual_aoa_bus(struct udev_device *dev, bool update_cache) {
    if (!dev) return 0u;
    fn_udev_str_t get_path = atomic_load_explicit(&g_real_udev_syspath, memory_order_acquire);
    struct udev_device *usb = avh_fm_usb_dev_node(dev);
    const char *usb_path = (usb && get_path) ? get_path(usb) : NULL;
    const char *dev_path = get_path ? get_path(dev) : NULL;

    long raw_bus = avh_fm_read_raw_busnum(usb);
    bool is_vhci = raw_bus >= 3 ||
                   (usb_path && avh_fm_contains(usb_path, "vhci_hcd")) ||
                   (dev_path && avh_fm_contains(dev_path, "vhci_hcd"));

    uint16_t vid = 0u, pid = 0u;
    if (usb && avh_fm_read_udev_ids(usb, &vid, &pid)) {
        if (is_vhci && avh_fm_is_aoa_ids(vid, pid)) {
            if (update_cache) {
                return avh_fm_aoa_cache_assign(usb_path);
            }
            uint8_t cached = avh_fm_aoa_cache_lookup(usb_path);
            return cached ? cached : avh_fm_aoa_cache_assign(usb_path);
        }
        return 0u;
    }

    if (usb_path) {
        uint8_t cached = avh_fm_aoa_cache_lookup(usb_path);
        if (cached) return cached;
    }
    if (dev_path) {
        uint8_t cached = avh_fm_aoa_cache_lookup(dev_path);
        if (cached) return cached;
    }
    return 0u;
}

static void avh_fm_track_real_bus1(struct udev_device *dev) {
    struct udev_device *usb = avh_fm_usb_dev_node(dev);
    if (!usb || usb != dev) return;
    fn_udev_str_t get_act = atomic_load_explicit(&g_real_udev_action, memory_order_acquire);
    const char *act = get_act ? get_act(dev) : NULL;
    if (!act) return;
    if (strcmp(act, "add") == 0) {
        long raw_bus = avh_fm_read_raw_busnum(usb);
        if (raw_bus == 1) {
            uint16_t vid = 0u, pid = 0u;
            if (!avh_fm_read_udev_ids(usb, &vid, &pid) || !avh_fm_is_wifi_ids(vid, pid)) {
                /* Ignore root hub (1d6b:*). */
                if (vid != 0x1d6bu) {
                    atomic_store_explicit(&g_fm_bus1_real_busy, 1u, memory_order_release);
                }
            }
        }
    } else if (strcmp(act, "remove") == 0) {
        fn_udev_str_t get_name = atomic_load_explicit(&g_real_udev_sysname, memory_order_acquire);
        const char *name = get_name ? get_name(dev) : NULL;
        if (name && strcmp(name, "1-1") == 0) {
            atomic_store_explicit(&g_fm_bus1_real_busy, 0u, memory_order_release);
        }
    }
}

AVH_EXPORT struct udev_device *udev_monitor_receive_device(struct udev_monitor *mon) {
    avh_fm_ensure_udev_syms();
    fn_udev_recv_t real_recv = atomic_load_explicit(&g_real_udev_recv, memory_order_acquire);
    if (AVH_UNLIKELY(!real_recv)) {
        return NULL;
    }

    struct udev_device *dev = real_recv(mon);
    if (!dev || avh_fm_bypass()) {
        return dev;
    }

    if (avh_fm_udev_is_wifi(dev, true)) {
        struct udev_device *usb = avh_fm_usb_dev_node(dev);
        uint16_t vid = 0u, pid = 0u;
        if (usb == dev && avh_fm_read_udev_ids(usb, &vid, &pid)) {
            avh_fm_note_usb("hide_wifi", vid, pid, avh_fm_read_raw_busnum(usb));
        }
        fn_udev_unref_t real_unref = atomic_load_explicit(&g_real_udev_unref, memory_order_acquire);
        if (real_unref) {
            real_unref(dev);
        }
        return NULL;
    }

    uint8_t aoa_bus = avh_fm_udev_virtual_aoa_bus(dev, true);
    if (aoa_bus != 0u) {
        struct udev_device *usb = avh_fm_usb_dev_node(dev);
        uint16_t vid = 0u, pid = 0u;
        if (usb == dev && avh_fm_read_udev_ids(usb, &vid, &pid)) {
            avh_fm_note_usb("map_aoa", vid, pid, (long)aoa_bus);
        }
    } else {
        avh_fm_track_real_bus1(dev);
    }
    return dev;
}

AVH_EXPORT const char *udev_device_get_sysattr_value(struct udev_device *dev,
                                                     const char *sysattr) {
    avh_fm_ensure_udev_syms();
    fn_udev_sysattr_t real_attr = atomic_load_explicit(&g_real_udev_sysattr, memory_order_acquire);
    if (AVH_UNLIKELY(!real_attr)) {
        return NULL;
    }
    if (!dev || !sysattr || avh_fm_bypass()) {
        return real_attr(dev, sysattr);
    }
    if (strcmp(sysattr, "busnum") == 0) {
        if (avh_fm_udev_is_wifi(dev, false)) {
            return "99";
        }
        uint8_t aoa_bus = avh_fm_udev_virtual_aoa_bus(dev, false);
        if (aoa_bus == 1u) return "1";
        if (aoa_bus == 2u) return "2";
    }
    return real_attr(dev, sysattr);
}

AVH_EXPORT const char *udev_device_get_sysname(struct udev_device *dev) {
    avh_fm_ensure_udev_syms();
    fn_udev_str_t real_name = atomic_load_explicit(&g_real_udev_sysname, memory_order_acquire);
    if (AVH_UNLIKELY(!real_name)) {
        return NULL;
    }
    if (!dev || avh_fm_bypass()) {
        return real_name(dev);
    }
    if (avh_fm_udev_is_wifi(dev, false)) {
        return "99-1";
    }
    uint8_t aoa_bus = avh_fm_udev_virtual_aoa_bus(dev, false);
    if (aoa_bus == 1u) return "1-1";
    if (aoa_bus == 2u) return "2-1";
    return real_name(dev);
}

static bool avh_fm_libusb_desc(struct libusb_device *dev, struct avh_fm_usb_desc *desc) {
    fn_fm_get_desc_t get_desc = atomic_load_explicit(&g_real_fm_get_desc, memory_order_acquire);
    if (!dev || !get_desc) return false;
    memset(desc, 0, sizeof(*desc));
    return get_desc(dev, desc) == 0;
}

AVH_EXPORT uint8_t libusb_get_bus_number(struct libusb_device *dev) {
    avh_fm_ensure_libusb_syms();
    fn_fm_bus_num_t real_bus_fn = atomic_load_explicit(&g_real_fm_bus_num, memory_order_acquire);
    if (AVH_UNLIKELY(!real_bus_fn || !dev)) {
        return 0u;
    }
    uint8_t real_bus = real_bus_fn(dev);
    if (avh_fm_bypass()) {
        return real_bus;
    }
    struct avh_fm_usb_desc desc;
    if (!avh_fm_libusb_desc(dev, &desc)) {
        return real_bus;
    }
    if (real_bus < 3u && avh_fm_is_wifi_ids(desc.idVendor, desc.idProduct)) {
        return 99u;
    }
    if (real_bus >= 3u && avh_fm_is_aoa_ids(desc.idVendor, desc.idProduct)) {
        uint8_t mapped = atomic_load_explicit(&g_fm_active_aoa_bus, memory_order_acquire);
        return (mapped == 1u || mapped == 2u) ? mapped : 1u;
    }
    return real_bus;
}

AVH_EXPORT int libusb_get_port_numbers(struct libusb_device *dev,
                                       uint8_t *port_numbers,
                                       int port_numbers_len) {
    avh_fm_ensure_libusb_syms();
    fn_fm_port_nums_t real_ports = atomic_load_explicit(&g_real_fm_port_nums, memory_order_acquire);
    if (AVH_UNLIKELY(!real_ports)) {
        return 0;
    }
    if (!dev || !port_numbers || port_numbers_len <= 0 || avh_fm_bypass()) {
        return real_ports(dev, port_numbers, port_numbers_len);
    }
    fn_fm_bus_num_t real_bus_fn = atomic_load_explicit(&g_real_fm_bus_num, memory_order_acquire);
    if (real_bus_fn) {
        uint8_t real_bus = real_bus_fn(dev);
        struct avh_fm_usb_desc desc;
        if (real_bus >= 3u &&
            avh_fm_libusb_desc(dev, &desc) &&
            avh_fm_is_aoa_ids(desc.idVendor, desc.idProduct)) {
            port_numbers[0] = 1u;
            return 1;
        }
    }
    return real_ports(dev, port_numbers, port_numbers_len);
}

#endif /* AVH_FUNCMNG_USB_H */
