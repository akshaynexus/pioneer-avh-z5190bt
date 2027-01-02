/*
 * avh_aap_bus.c - ARMv7 glibc-2.19 LD_PRELOAD USB bus mapper for Pioneer aap_manager
 *                 / libaapsink.so (libavh_aap_bus.so).
 *
 * Problem solved (verified from AVH-Z5190BT 8.11 usr/lib/libaapsink.so):
 *   android::PipeTransport only accepts USB buses 1 and 2:
 *     - PipeTransport::convertPortNumberToType(int bus) returns 1 for bus 1,
 *       2 for bus 2, and 0xFF (255) for any bus >= 3.
 *     - PipeTransport::enableUsbPort(int mask) enables a single bus mask
 *       (1 = USB1, 2 = USB2; mask 3 or >= 4 is rejected as unsupported).
 *     - PipeTransport::isEnabledUsbPort(int bus) checks
 *       (enabled_port_mask & convertPortNumberToType(bus)) != 0.
 *     - PipeTransport::init() and PipeTransport::initDevice() query
 *       libusb_get_bus_number(dev), reject disabled buses, save connected_bus,
 *       and initDevice() returns false if bus is neither 1 nor 2.
 *     - PipeTransport's hotplug callback queries libusb_get_port_number(dev)
 *       (ignoring port == 0 as "internal port") and libusb_get_bus_number(dev).
 *     - PipeTransport::onDetectDisconnection(dev) ignores disconnect if
 *       libusb_get_bus_number(dev) != this->connected_bus.
 *
 *   Because Panasonic/Pioneer EHCI controllers occupy USB buses 1 and 2,
 *   Linux vhci-hcd virtual AOA devices enumerate on bus >= 3 and are rejected.
 *
 * Behavior:
 *   - Constructor immediately strips libavh_aap_bus.so from LD_PRELOAD so child
 *     processes never inherit this interposer.
 *   - Honors /tmp/avh-bypass: when present, every call is a 100% pass-through.
 *   - Leaves physical USB devices on buses 1 and 2 untouched, except the AIC
 *     Wi-Fi adapter: PipeTransport takes any unknown device for a phone, sends
 *     it the Android accessory requests while its driver is loading, then
 *     reports an incompatible device after 10 seconds. It is reported on the
 *     bus Pioneer has not enabled and on port 0, which it calls "internal".
 *     (A bus above 2 would not do: its type 0xFF passes isEnabledUsbPort.)
 *   - Leaves ALL non-AOA devices on bus >= 3 (including vhci-hcd root hubs
 *     1d6b:0002) 100% untouched.
 *   - ONLY for virtual AOA phone devices (real bus >= 3, VID 0x18d1,
 *     PID 0x2d00..=0x2d05):
 *       * Maps libusb_get_bus_number(dev) cleanly to:
 *           1) The exact port enabled by PipeTransport::enableUsbPort(1 or 2)
 *              if observed (required because Pioneer only enables one port at
 *              a time in isEnabledUsbPort()).
 *           2) Otherwise bus 2, or bus 1 if bus 2 is occupied by a non-root-hub
 *              physical device (observed via libusb_get_device_list()).
 *       * Caches (dev -> mapped_bus) across the device's lifetime so init(),
 *         hotplug arrive, initDevice(), and onDetectDisconnection() always see
 *         the exact same mapped bus number.
 *       * Ensures libusb_get_port_number(dev) returns >= 1 (preserving non-zero
 *         real ports) so the hotplug callback never ignores a virtual AOA phone
 *         as an internal root hub.
 */
#include "avh_dap_sys.h"

#ifndef AVH_AAP_BYPASS_PATH
#define AVH_AAP_BYPASS_PATH "/tmp/avh-bypass"
#endif

#define AVH_AOA_VID          0x18d1u
#define AVH_AOA_PID_MIN      0x2d00u
#define AVH_AOA_PID_MAX      0x2d05u
#define AVH_USB_CLASS_HUB    0x09u
#define AVH_CACHE_SLOTS      16u

/* Minimal ABI-exact libusb-1.0 declarations (matches libusb-1.0.so.0.1.0). */
struct libusb_context;
struct libusb_device;

struct libusb_device_descriptor {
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

_Static_assert(sizeof(struct libusb_device_descriptor) == 18u,
               "libusb_device_descriptor must be 18 bytes");

typedef uint8_t (*fn_get_bus_number_t)(struct libusb_device *dev);
typedef uint8_t (*fn_get_port_number_t)(struct libusb_device *dev);
typedef long    (*fn_get_device_list_t)(struct libusb_context *ctx,
                                        struct libusb_device ***list);
typedef int     (*fn_get_device_descriptor_t)(struct libusb_device *dev,
                                              struct libusb_device_descriptor *desc);
typedef uint8_t (*fn_get_device_address_t)(struct libusb_device *dev);
typedef void    (*fn_enable_usb_port_t)(void *self, int port_mask);

AVH_EXPORT uint8_t libusb_get_bus_number(struct libusb_device *dev);
AVH_EXPORT uint8_t libusb_get_port_number(struct libusb_device *dev);
AVH_EXPORT long    libusb_get_device_list(struct libusb_context *ctx,
                                          struct libusb_device ***list);
AVH_EXPORT void    _ZN7android13PipeTransport13enableUsbPortEi(void *self,
                                                               int port_mask);

static avh_spinlock_t g_sym_lock   = 0u;
static avh_spinlock_t g_cache_lock = 0u;

static void *g_libusb_handle  = NULL;
static void *g_aapsink_handle = NULL;

static _Atomic(fn_get_bus_number_t)        g_real_get_bus_number        = NULL;
static _Atomic(fn_get_port_number_t)       g_real_get_port_number       = NULL;
static _Atomic(fn_get_device_list_t)       g_real_get_device_list       = NULL;
static _Atomic(fn_get_device_descriptor_t) g_real_get_device_descriptor = NULL;
static _Atomic(fn_get_device_address_t)    g_real_get_device_address    = NULL;
static _Atomic(fn_enable_usb_port_t)       g_real_enable_usb_port       = NULL;

/* Observed PipeTransport::enableUsbPort() mask: 0 = unknown/disabled, 1 = USB1, 2 = USB2. */
static _Atomic uint8_t g_enabled_port  = 0u;
/* Observed from libusb_get_device_list(): non-zero if a non-hub physical device is on bus 2. */
static _Atomic uint8_t g_bus2_occupied = 0u;

typedef struct {
    const struct libusb_device *dev;
    uint8_t real_bus;
    uint8_t mapped_bus;
    uint8_t valid;
} avh_bus_cache_slot_t;

static avh_bus_cache_slot_t g_bus_cache[AVH_CACHE_SLOTS];
static uint32_t             g_bus_cache_next = 0u;

__attribute__((constructor))
static void avh_aap_bus_ctor(void) {
    avh_strip_ld_preload("libavh_aap_bus.so");
}

static bool avh_bypass_active(void) {
    return access(AVH_AAP_BYPASS_PATH, F_OK) == 0;
}

static void *resolve_libusb_sym(const char *name, const void *self_ptr) {
    void *p = dlsym(RTLD_NEXT, name);
    if (p && p != self_ptr) {
        return p;
    }
    if (!g_libusb_handle) {
        g_libusb_handle = dlopen("libusb-1.0.so.0", RTLD_LAZY | RTLD_NOLOAD);
        if (!g_libusb_handle) {
            g_libusb_handle = dlopen("libusb-1.0.so.0", RTLD_LAZY | RTLD_LOCAL);
        }
    }
    if (g_libusb_handle) {
        p = dlsym(g_libusb_handle, name);
        if (p && p != self_ptr) {
            return p;
        }
    }
    return NULL;
}

static void ensure_libusb_syms(void) {
    if (AVH_LIKELY(atomic_load_explicit(&g_real_get_bus_number, memory_order_acquire) != NULL &&
                   atomic_load_explicit(&g_real_get_device_descriptor, memory_order_acquire) != NULL)) {
        return;
    }

    int saved_errno = errno;
    avh_spin_lock(&g_sym_lock);

    if (!atomic_load_explicit(&g_real_get_bus_number, memory_order_relaxed)) {
        void *p = resolve_libusb_sym("libusb_get_bus_number",
                                     (const void *)(uintptr_t)&libusb_get_bus_number);
        if (p) {
            atomic_store_explicit(&g_real_get_bus_number,
                                  (fn_get_bus_number_t)(uintptr_t)p,
                                  memory_order_release);
        }
    }
    if (!atomic_load_explicit(&g_real_get_port_number, memory_order_relaxed)) {
        void *p = resolve_libusb_sym("libusb_get_port_number",
                                     (const void *)(uintptr_t)&libusb_get_port_number);
        if (p) {
            atomic_store_explicit(&g_real_get_port_number,
                                  (fn_get_port_number_t)(uintptr_t)p,
                                  memory_order_release);
        }
    }
    if (!atomic_load_explicit(&g_real_get_device_list, memory_order_relaxed)) {
        void *p = resolve_libusb_sym("libusb_get_device_list",
                                     (const void *)(uintptr_t)&libusb_get_device_list);
        if (p) {
            atomic_store_explicit(&g_real_get_device_list,
                                  (fn_get_device_list_t)(uintptr_t)p,
                                  memory_order_release);
        }
    }
    if (!atomic_load_explicit(&g_real_get_device_descriptor, memory_order_relaxed)) {
        void *p = resolve_libusb_sym("libusb_get_device_descriptor", NULL);
        if (p) {
            atomic_store_explicit(&g_real_get_device_descriptor,
                                  (fn_get_device_descriptor_t)(uintptr_t)p,
                                  memory_order_release);
        }
    }
    if (!atomic_load_explicit(&g_real_get_device_address, memory_order_relaxed)) {
        void *p = resolve_libusb_sym("libusb_get_device_address", NULL);
        if (p) {
            atomic_store_explicit(&g_real_get_device_address,
                                  (fn_get_device_address_t)(uintptr_t)p,
                                  memory_order_release);
        }
    }

    avh_spin_unlock(&g_sym_lock);
    errno = saved_errno;
}

static fn_enable_usb_port_t ensure_enable_usb_port(void) {
    fn_enable_usb_port_t fn = atomic_load_explicit(&g_real_enable_usb_port, memory_order_acquire);
    if (AVH_LIKELY(fn != NULL)) {
        return fn;
    }

    int saved_errno = errno;
    avh_spin_lock(&g_sym_lock);
    fn = atomic_load_explicit(&g_real_enable_usb_port, memory_order_relaxed);
    if (!fn) {
        const void *self_ptr =
            (const void *)(uintptr_t)&_ZN7android13PipeTransport13enableUsbPortEi;
        void *p = dlsym(RTLD_NEXT, "_ZN7android13PipeTransport13enableUsbPortEi");
        if (!p || p == self_ptr) {
            /* Only inspect libaapsink.so if already loaded; never force-load it. */
            if (!g_aapsink_handle) {
                g_aapsink_handle = dlopen("libaapsink.so", RTLD_LAZY | RTLD_NOLOAD);
            }
            if (g_aapsink_handle) {
                p = dlsym(g_aapsink_handle, "_ZN7android13PipeTransport13enableUsbPortEi");
            }
        }
        if (p && p != self_ptr) {
            fn = (fn_enable_usb_port_t)(uintptr_t)p;
            atomic_store_explicit(&g_real_enable_usb_port, fn, memory_order_release);
        }
    }
    avh_spin_unlock(&g_sym_lock);
    errno = saved_errno;
    return fn;
}

static bool is_virtual_aoa_device(struct libusb_device *dev, uint8_t real_bus) {
    if (!dev || real_bus < 3u) {
        return false;
    }

    fn_get_device_descriptor_t get_desc =
        atomic_load_explicit(&g_real_get_device_descriptor, memory_order_acquire);
    if (AVH_UNLIKELY(!get_desc)) {
        return false;
    }

    struct libusb_device_descriptor desc;
    memset(&desc, 0, sizeof(desc));
    if (get_desc(dev, &desc) != 0) {
        return false;
    }

    return desc.idVendor == AVH_AOA_VID &&
           desc.idProduct >= AVH_AOA_PID_MIN &&
           desc.idProduct <= AVH_AOA_PID_MAX;
}

/* The wireless adapter, in its storage mode or either Wi-Fi mode. */
static bool is_wifi_adapter(struct libusb_device *dev) {
    fn_get_device_descriptor_t get_desc =
        atomic_load_explicit(&g_real_get_device_descriptor, memory_order_acquire);
    struct libusb_device_descriptor desc;
    memset(&desc, 0, sizeof(desc));
    if (!dev || !get_desc || get_desc(dev, &desc) != 0) {
        return false;
    }
    return desc.idVendor == 0xa69cu ||
           (desc.idVendor == 0x1111u && desc.idProduct == 0x1111u);
}

/* Only one port is enabled at a time, so the other one is never searched. */
static uint8_t hidden_bus(void) {
    return atomic_load_explicit(&g_enabled_port, memory_order_acquire) == 2u ? 1u : 2u;
}

static void cache_evict_dev(const struct libusb_device *dev) {
    if (!dev) return;
    avh_spin_lock(&g_cache_lock);
    for (uint32_t i = 0u; i < AVH_CACHE_SLOTS; ++i) {
        if (g_bus_cache[i].valid && g_bus_cache[i].dev == dev) {
            g_bus_cache[i].valid = 0u;
        }
    }
    avh_spin_unlock(&g_cache_lock);
}

static void cache_clear_all(void) {
    avh_spin_lock(&g_cache_lock);
    for (uint32_t i = 0u; i < AVH_CACHE_SLOTS; ++i) {
        g_bus_cache[i].valid = 0u;
    }
    avh_spin_unlock(&g_cache_lock);
}

static uint8_t choose_mapped_bus(void) {
    /*
     * Priority 1: Honor Pioneer PipeTransport::enableUsbPort(1 or 2) if observed.
     * PipeTransport::isEnabledUsbPort() only accepts the single enabled port.
     */
    uint8_t enabled = atomic_load_explicit(&g_enabled_port, memory_order_acquire);
    if (enabled == 1u || enabled == 2u) {
        return enabled;
    }

    /*
     * Priority 2: Map to USB bus 2 by default, or USB bus 1 if bus 2 is occupied
     * by a physical non-root-hub device.
     */
    uint8_t bus2_occ = atomic_load_explicit(&g_bus2_occupied, memory_order_acquire);
    return bus2_occ ? 1u : 2u;
}

static uint8_t lookup_or_assign_bus(const struct libusb_device *dev, uint8_t real_bus) {
    avh_spin_lock(&g_cache_lock);

    for (uint32_t i = 0u; i < AVH_CACHE_SLOTS; ++i) {
        if (g_bus_cache[i].valid &&
            g_bus_cache[i].dev == dev &&
            g_bus_cache[i].real_bus == real_bus) {
            uint8_t mapped = g_bus_cache[i].mapped_bus;
            avh_spin_unlock(&g_cache_lock);
            return mapped;
        }
    }

    uint8_t mapped = choose_mapped_bus();

    /* Prefer an empty slot or a stale slot for the same pointer. */
    uint32_t slot = AVH_CACHE_SLOTS;
    for (uint32_t i = 0u; i < AVH_CACHE_SLOTS; ++i) {
        if (!g_bus_cache[i].valid || g_bus_cache[i].dev == dev) {
            slot = i;
            break;
        }
    }
    if (slot == AVH_CACHE_SLOTS) {
        slot = g_bus_cache_next % AVH_CACHE_SLOTS;
        g_bus_cache_next = (g_bus_cache_next + 1u) % AVH_CACHE_SLOTS;
    }

    g_bus_cache[slot].dev        = dev;
    g_bus_cache[slot].real_bus   = real_bus;
    g_bus_cache[slot].mapped_bus = mapped;
    g_bus_cache[slot].valid      = 1u;

    avh_spin_unlock(&g_cache_lock);
    return mapped;
}

AVH_EXPORT long libusb_get_device_list(struct libusb_context *ctx,
                                       struct libusb_device ***list) {
    ensure_libusb_syms();
    fn_get_device_list_t real_list =
        atomic_load_explicit(&g_real_get_device_list, memory_order_acquire);
    if (AVH_UNLIKELY(!real_list)) {
        return -1;
    }

    long count = real_list(ctx, list);
    if (count <= 0 || !list || !*list) {
        return count;
    }

    fn_get_bus_number_t real_bus_fn =
        atomic_load_explicit(&g_real_get_bus_number, memory_order_acquire);
    fn_get_device_descriptor_t real_desc_fn =
        atomic_load_explicit(&g_real_get_device_descriptor, memory_order_acquire);
    fn_get_device_address_t real_addr_fn =
        atomic_load_explicit(&g_real_get_device_address, memory_order_acquire);

    if (AVH_LIKELY(real_bus_fn != NULL)) {
        bool bus2_occupied = false;
        struct libusb_device **devs = *list;
        for (long i = 0; i < count; ++i) {
            struct libusb_device *d = devs[i];
            if (!d) continue;
            if (real_bus_fn(d) != 2u) continue;

            /* Mirror PipeTransport::init() root-hub check: addr == 1 && class == 9. */
            bool is_root_hub = false;
            if (real_addr_fn && real_desc_fn) {
                uint8_t addr = real_addr_fn(d);
                struct libusb_device_descriptor desc;
                memset(&desc, 0, sizeof(desc));
                if (addr == 1u &&
                    real_desc_fn(d, &desc) == 0 &&
                    desc.bDeviceClass == AVH_USB_CLASS_HUB) {
                    is_root_hub = true;
                }
            }
            if (!is_root_hub) {
                bus2_occupied = true;
                break;
            }
        }
        atomic_store_explicit(&g_bus2_occupied,
                              bus2_occupied ? 1u : 0u,
                              memory_order_release);
    }

    return count;
}

AVH_EXPORT uint8_t libusb_get_bus_number(struct libusb_device *dev) {
    ensure_libusb_syms();
    fn_get_bus_number_t real_bus_fn =
        atomic_load_explicit(&g_real_get_bus_number, memory_order_acquire);
    if (AVH_UNLIKELY(!real_bus_fn || !dev)) {
        return 0u;
    }

    uint8_t real_bus = real_bus_fn(dev);

    /* Physical buses 1 and 2 keep their number; only the adapter is hidden. */
    if (AVH_LIKELY(real_bus < 3u)) {
        cache_evict_dev(dev);
        return is_wifi_adapter(dev) && !avh_bypass_active() ? hidden_bus() : real_bus;
    }

    if (avh_bypass_active()) {
        return real_bus;
    }

    if (!is_virtual_aoa_device(dev, real_bus)) {
        cache_evict_dev(dev);
        return real_bus;
    }

    return lookup_or_assign_bus(dev, real_bus);
}

AVH_EXPORT uint8_t libusb_get_port_number(struct libusb_device *dev) {
    ensure_libusb_syms();
    fn_get_port_number_t real_port_fn =
        atomic_load_explicit(&g_real_get_port_number, memory_order_acquire);
    if (AVH_UNLIKELY(!real_port_fn || !dev)) {
        return 0u;
    }

    uint8_t real_port = real_port_fn(dev);
    if (AVH_LIKELY(real_port != 0u)) {
        return is_wifi_adapter(dev) && !avh_bypass_active() ? 0u : real_port;
    }

    if (avh_bypass_active()) {
        return 0u;
    }

    fn_get_bus_number_t real_bus_fn =
        atomic_load_explicit(&g_real_get_bus_number, memory_order_acquire);
    if (real_bus_fn) {
        uint8_t real_bus = real_bus_fn(dev);
        if (is_virtual_aoa_device(dev, real_bus)) {
            /* Prevent libaapsink.so hotplug callback from dropping port 0 as "internal port". */
            return 1u;
        }
    }

    return 0u;
}

AVH_EXPORT void _ZN7android13PipeTransport13enableUsbPortEi(void *self,
                                                            int port_mask) {
    if (port_mask == 1 || port_mask == 2) {
        uint8_t prev = atomic_exchange_explicit(&g_enabled_port,
                                                (uint8_t)port_mask,
                                                memory_order_acq_rel);
        if (prev != (uint8_t)port_mask) {
            /* New port selection before PipeTransport::init(); drop stale cache entries. */
            cache_clear_all();
        }
    } else if (port_mask == 0) {
        atomic_store_explicit(&g_enabled_port, 0u, memory_order_release);
        cache_clear_all();
    }

    fn_enable_usb_port_t real_fn = ensure_enable_usb_port();
    if (AVH_LIKELY(real_fn != NULL)) {
        real_fn(self, port_mask);
    }
}
