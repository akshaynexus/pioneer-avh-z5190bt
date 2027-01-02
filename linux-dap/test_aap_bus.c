/*
 * test_aap_bus.c - Host (x86_64) and ARMv7 (qemu-arm + Pioneer glibc 2.19)
 *                  verification harness for libavh_aap_bus.so and
 *                  libavh_airplay_iface.so.
 *
 * Build roles (all self-contained in this single test file):
 *   -DAVH_BUILD_MOCK_LIBUSB   -> builds libmock_usb.so (mock libusb-1.0 + PipeTransport)
 *   -DAVH_BUILD_MOCK_AIRPLAY  -> builds libmock_airplay.so (mock libAirPlay + CoreUtils)
 *   -DAVH_TEST_WITH_MOCK_SO   -> test binary linked against libmock_usb.so
 *   -DAVH_TEST_AIRPLAY        -> test binary linked against libmock_airplay.so
 *   (default / --real-libusb) -> test binary exercising Pioneer's real libusb-1.0.so.0.1.0
 */
#include "avh_dap_sys.h"

#ifndef AVH_TEST_BYPASS
#define AVH_TEST_BYPASS "./bypass"
#endif

#ifndef AVH_TEST_CARPLAY_IFACE_PATH
#define AVH_TEST_CARPLAY_IFACE_PATH "./iface"
#endif

/* ==================== Shared USB Descriptor Struct ==================== */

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

#if defined(AVH_BUILD_MOCK_LIBUSB)

typedef struct mock_usb_dev {
    uint8_t bus;
    uint8_t port;
    uint8_t addr;
    struct libusb_device_descriptor desc;
} mock_usb_dev_t;

static mock_usb_dev_t        g_devs[32];
static struct libusb_device *g_list[32];
static long                  g_dev_count = 0;
static int                   g_enabled_mask = 0;

AVH_EXPORT void mock_usb_reset(void) {
    g_dev_count = 0;
    g_enabled_mask = 0;
    memset(g_devs, 0, sizeof(g_devs));
    memset(g_list, 0, sizeof(g_list));
}

AVH_EXPORT struct libusb_device *mock_usb_add(uint8_t bus, uint8_t port, uint8_t addr,
                                              uint8_t cls, uint16_t vid, uint16_t pid) {
    if (g_dev_count >= 32) return NULL;
    mock_usb_dev_t *d = &g_devs[g_dev_count];
    d->bus  = bus;
    d->port = port;
    d->addr = addr;
    d->desc.bLength = 18u;
    d->desc.bDescriptorType = 1u;
    d->desc.bDeviceClass = cls;
    d->desc.idVendor = vid;
    d->desc.idProduct = pid;
    g_list[g_dev_count] = (struct libusb_device *)d;
    ++g_dev_count;
    return (struct libusb_device *)d;
}

AVH_EXPORT void mock_usb_mutate(struct libusb_device *dev, uint8_t bus, uint8_t port,
                                uint8_t addr, uint8_t cls, uint16_t vid, uint16_t pid) {
    mock_usb_dev_t *d = (mock_usb_dev_t *)dev;
    if (!d) return;
    d->bus  = bus;
    d->port = port;
    d->addr = addr;
    d->desc.bDeviceClass = cls;
    d->desc.idVendor = vid;
    d->desc.idProduct = pid;
}

AVH_EXPORT int mock_pipe_enabled_mask(void) {
    return g_enabled_mask;
}

AVH_EXPORT uint8_t libusb_get_bus_number(struct libusb_device *dev) {
    return dev ? ((const mock_usb_dev_t *)dev)->bus : 0u;
}

AVH_EXPORT uint8_t libusb_get_port_number(struct libusb_device *dev) {
    return dev ? ((const mock_usb_dev_t *)dev)->port : 0u;
}

AVH_EXPORT uint8_t libusb_get_device_address(struct libusb_device *dev) {
    return dev ? ((const mock_usb_dev_t *)dev)->addr : 0u;
}

AVH_EXPORT int libusb_get_device_descriptor(struct libusb_device *dev,
                                            struct libusb_device_descriptor *desc) {
    if (!dev || !desc) return -1;
    memcpy(desc, &((const mock_usb_dev_t *)dev)->desc, sizeof(*desc));
    return 0;
}

AVH_EXPORT long libusb_get_device_list(struct libusb_context *ctx,
                                       struct libusb_device ***list) {
    (void)ctx;
    if (list) *list = g_list;
    return g_dev_count;
}

AVH_EXPORT void _ZN7android13PipeTransport13enableUsbPortEi(void *self, int port_mask) {
    (void)self;
    if (port_mask >= 0 && port_mask <= 2) {
        g_enabled_mask = port_mask;
    }
}

#elif defined(AVH_BUILD_MOCK_AIRPLAY)

static char g_last_iface[32];
static int  g_set_calls  = 0;
static int  g_ctrl_calls = 0;

AVH_EXPORT void mock_airplay_reset(void) {
    g_last_iface[0] = '\0';
    g_set_calls = 0;
    g_ctrl_calls = 0;
}

AVH_EXPORT const char *mock_airplay_last_iface(void) { return g_last_iface; }
AVH_EXPORT int         mock_airplay_set_calls(void)  { return g_set_calls; }
AVH_EXPORT int         mock_airplay_ctrl_calls(void) { return g_ctrl_calls; }

AVH_EXPORT void *CFStringCreateWithCString(const void *alloc, const char *cStr, uint32_t enc) {
    (void)alloc;
    (void)enc;
    if (!cStr) return NULL;
    size_t n = strlen(cStr) + 1u;
    char *copy = (char *)malloc(n);
    if (copy) memcpy(copy, cStr, n);
    return copy;
}

AVH_EXPORT char *CFGetCString(const void *inObj, char *inBuf, size_t inMaxLen) {
    if (!inBuf || inMaxLen == 0u) return NULL;
    if (!inObj) {
        inBuf[0] = '\0';
        return inBuf;
    }
    const char *s = (const char *)inObj;
    size_t n = strlen(s);
    if (n >= inMaxLen) n = inMaxLen - 1u;
    memcpy(inBuf, s, n);
    inBuf[n] = '\0';
    return inBuf;
}

AVH_EXPORT void CFRelease(const void *cf) {
    free((void *)(uintptr_t)cf);
}

AVH_EXPORT int AirPlayReceiverServerSetProperty(void *inServer, uint32_t inFlags,
                                                const void *inProperty, const void *inQualifier,
                                                const void *inValue) {
    (void)inServer;
    (void)inFlags;
    (void)inQualifier;
    ++g_set_calls;
    if (inProperty && strcmp((const char *)inProperty, "interfaceName") == 0 && inValue) {
        CFGetCString(inValue, g_last_iface, sizeof(g_last_iface));
    }
    return 0;
}

AVH_EXPORT int AirPlayReceiverServerControl(void *inServer, uint32_t inFlags,
                                            const void *inCommand, const void *inQualifier,
                                            const void *inParams, void *outResponse) {
    (void)inServer;
    (void)inFlags;
    (void)inCommand;
    (void)inQualifier;
    (void)inParams;
    (void)outResponse;
    ++g_ctrl_calls;
    return 0;
}

#else /* Test runner executable */

static int g_pass = 0;
static int g_fail = 0;

#define CHECK(cond, msg)                                                       \
    do {                                                                       \
        if (cond) {                                                            \
            ++g_pass;                                                          \
        } else {                                                               \
            ++g_fail;                                                          \
            fprintf(stderr, "  [FAIL] %s (line %d)\n", (msg), __LINE__);       \
        }                                                                      \
    } while (0)

static void touch_file(const char *path, const char *content) {
    int fd = open(path, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0644);
    if (fd >= 0) {
        if (content && content[0]) {
            size_t len = strlen(content);
            (void)write(fd, content, len);
        }
        (void)close(fd);
    }
}

static void check_ld_preload_stripped(const char *soname) {
    const char *env_val = getenv("LD_PRELOAD");
    const char *expect  = getenv("AVH_TEST_EXPECT_LD_PRELOAD");
    if (expect) {
        CHECK(env_val != NULL && strcmp(env_val, expect) == 0,
              "multi-entry LD_PRELOAD self-strip preserved siblings");
    } else {
        CHECK(env_val == NULL || env_val[0] == '\0',
              "sole LD_PRELOAD self-stripped completely");
    }
    (void)soname;
}

/* ==================== Mode 2: Real Pioneer libusb-1.0.so.0.1.0 Test ==================== */

/*
 * Verified binary layout of struct libusb_device in Pioneer's
 * usr/lib/libusb-1.0.so.0.1.0 (ARMv7 Thumb-2):
 *   +0x20 (uint8_t)  bus_number       (libusb_get_bus_number: ldrb r0, [r0, #0x20])
 *   +0x21 (uint8_t)  port_number      (libusb_get_port_number: ldrb r0, [r0, #0x21])
 *   +0x22 (uint8_t)  device_address   (libusb_get_device_address: ldrb r0, [r0, #0x22])
 *   +0x3c (18 bytes) device_descriptor (libusb_get_device_descriptor: copies [r0+0x3c..+0x4e])
 */
typedef struct {
    uint8_t pad0[0x20];
    uint8_t bus_number;
    uint8_t port_number;
    uint8_t device_address;
    uint8_t pad1[0x3c - 0x23];
    struct libusb_device_descriptor device_descriptor;
    uint8_t pad2[64];
} pioneer_libusb_dev_t;

_Static_assert(offsetof(pioneer_libusb_dev_t, bus_number) == 0x20u, "bus_number offset");
_Static_assert(offsetof(pioneer_libusb_dev_t, port_number) == 0x21u, "port_number offset");
_Static_assert(offsetof(pioneer_libusb_dev_t, device_address) == 0x22u, "device_address offset");
_Static_assert(offsetof(pioneer_libusb_dev_t, device_descriptor) == 0x3cu, "descriptor offset");

typedef uint8_t (*fn_bus_t)(struct libusb_device *);
typedef uint8_t (*fn_port_t)(struct libusb_device *);
typedef int     (*fn_desc_t)(struct libusb_device *, struct libusb_device_descriptor *);
typedef long    (*fn_list_t)(struct libusb_context *, struct libusb_device ***);
typedef void    (*fn_enable_t)(void *, int);

static void make_pioneer_dev(pioneer_libusb_dev_t *d,
                             uint8_t bus, uint8_t port, uint8_t addr,
                             uint8_t cls, uint16_t vid, uint16_t pid) {
    memset(d, 0, sizeof(*d));
    d->bus_number                    = bus;
    d->port_number                   = port;
    d->device_address                = addr;
    d->device_descriptor.bLength     = 18u;
    d->device_descriptor.bDescriptorType = 1u;
    d->device_descriptor.bDeviceClass = cls;
    d->device_descriptor.idVendor    = vid;
    d->device_descriptor.idProduct   = pid;
}

static int pioneer_convert_port_to_type(int bus) {
    if (bus == 1) return 1;
    if (bus == 2) return 2;
    return 0xff;
}

static int run_real_libusb_tests(void) {
    check_ld_preload_stripped("libavh_aap_bus.so");
    (void)unlink(AVH_TEST_BYPASS);

    void *h = dlopen("libusb-1.0.so.0", RTLD_LAZY | RTLD_LOCAL);
    CHECK(h != NULL, "dlopen real Pioneer libusb-1.0.so.0 succeeded");
    if (!h) {
        return 1;
    }

    /* Call through global PLT/RTLD_DEFAULT so LD_PRELOAD interposer is invoked. */
    fn_bus_t  get_bus  = (fn_bus_t)(uintptr_t)dlsym(RTLD_DEFAULT, "libusb_get_bus_number");
    fn_port_t get_port = (fn_port_t)(uintptr_t)dlsym(RTLD_DEFAULT, "libusb_get_port_number");
    fn_desc_t get_desc = (fn_desc_t)(uintptr_t)dlsym(h, "libusb_get_device_descriptor");
    fn_enable_t enable_port =
        (fn_enable_t)(uintptr_t)dlsym(RTLD_DEFAULT,
                                      "_ZN7android13PipeTransport13enableUsbPortEi");

    CHECK(get_bus != NULL, "resolved interposed libusb_get_bus_number");
    CHECK(get_port != NULL, "resolved interposed libusb_get_port_number");
    CHECK(get_desc != NULL, "resolved real libusb_get_device_descriptor");
    CHECK(enable_port != NULL, "resolved interposed PipeTransport::enableUsbPort");
    if (!get_bus || !get_port || !get_desc || !enable_port) {
        dlclose(h);
        return 1;
    }

    pioneer_libusb_dev_t phys_bus1, phys_bus2_wifi, vhci_hub, vhci_other;
    pioneer_libusb_dev_t vhci_aoa_2d00, vhci_aoa_2d01, vhci_aoa_2d05;

    make_pioneer_dev(&phys_bus1,      1u, 1u, 2u, 0x00u, 0x18d1u, 0x2d00u);
    make_pioneer_dev(&phys_bus2_wifi, 2u, 1u, 2u, 0x00u, 0xa69cu, 0x8d81u);
    make_pioneer_dev(&vhci_hub,       3u, 0u, 1u, 0x09u, 0x1d6bu, 0x0002u);
    make_pioneer_dev(&vhci_other,     3u, 1u, 2u, 0x00u, 0x046du, 0xc52bu);
    make_pioneer_dev(&vhci_aoa_2d00,  3u, 1u, 2u, 0x00u, 0x18d1u, 0x2d00u);
    make_pioneer_dev(&vhci_aoa_2d01,  3u, 0u, 3u, 0x00u, 0x18d1u, 0x2d01u);
    make_pioneer_dev(&vhci_aoa_2d05,  4u, 2u, 2u, 0x00u, 0x18d1u, 0x2d05u);

    /* Confirm real Pioneer libusb_get_device_descriptor reads our struct verbatim. */
    struct libusb_device_descriptor desc_chk;
    memset(&desc_chk, 0, sizeof(desc_chk));
    CHECK(get_desc((struct libusb_device *)&vhci_aoa_2d00, &desc_chk) == 0 &&
          desc_chk.idVendor == 0x18d1u && desc_chk.idProduct == 0x2d00u,
          "real Pioneer libusb_get_device_descriptor decodes synthetic struct");

    /* 1. Physical bus 1 & 2 devices untouched */
    CHECK(get_bus((struct libusb_device *)&phys_bus1) == 1u,
          "real-libusb: physical AOA phone on bus 1 untouched");
    CHECK(get_bus((struct libusb_device *)&phys_bus2_wifi) == 2u &&
          get_port((struct libusb_device *)&phys_bus2_wifi) == 0u,
          "real-libusb: physical AIC 88M80 hidden from the phone search");

    /* 2. Non-AOA devices on bus >= 3 untouched */
    CHECK(get_bus((struct libusb_device *)&vhci_hub) == 3u,
          "real-libusb: vhci root hub on bus 3 untouched");
    CHECK(get_port((struct libusb_device *)&vhci_hub) == 0u,
          "real-libusb: vhci root hub port 0 stays 0");
    CHECK(get_bus((struct libusb_device *)&vhci_other) == 3u,
          "real-libusb: non-AOA device on bus 3 untouched");

    /* 3. Virtual AOA devices on bus >= 3 map to bus 2 by default */
    uint8_t b0 = get_bus((struct libusb_device *)&vhci_aoa_2d00);
    uint8_t b1 = get_bus((struct libusb_device *)&vhci_aoa_2d01);
    uint8_t b5 = get_bus((struct libusb_device *)&vhci_aoa_2d05);
    CHECK(b0 == 2u && pioneer_convert_port_to_type(b0) == 2,
          "real-libusb: virtual AOA 18d1:2d00 on bus 3 maps to bus 2");
    CHECK(b1 == 2u, "real-libusb: virtual AOA 18d1:2d01 on bus 3 maps to bus 2");
    CHECK(b5 == 2u, "real-libusb: virtual AOA 18d1:2d05 on bus 4 maps to bus 2");
    CHECK(get_port((struct libusb_device *)&vhci_aoa_2d00) == 1u,
          "real-libusb: virtual AOA non-zero port preserved");
    CHECK(get_port((struct libusb_device *)&vhci_aoa_2d01) == 1u,
          "real-libusb: virtual AOA port 0 promoted to 1");
    CHECK(get_port((struct libusb_device *)&vhci_aoa_2d05) == 2u,
          "real-libusb: virtual AOA port 2 preserved");

    /* 4. Observing PipeTransport::enableUsbPort(1) remaps to bus 1 */
    enable_port(NULL, 1);
    CHECK(get_bus((struct libusb_device *)&vhci_aoa_2d00) == 1u,
          "real-libusb: after enableUsbPort(1), virtual AOA maps to bus 1");
    enable_port(NULL, 2);
    CHECK(get_bus((struct libusb_device *)&vhci_aoa_2d00) == 2u,
          "real-libusb: after enableUsbPort(2), virtual AOA maps to bus 2");

    /* 5. /tmp/avh-bypass disables all remapping cleanly */
    touch_file(AVH_TEST_BYPASS, "");
    CHECK(get_bus((struct libusb_device *)&vhci_aoa_2d00) == 3u,
          "real-libusb: /tmp/avh-bypass restores raw bus 3");
    CHECK(get_port((struct libusb_device *)&vhci_aoa_2d01) == 0u,
          "real-libusb: /tmp/avh-bypass restores raw port 0");
    (void)unlink(AVH_TEST_BYPASS);
    CHECK(get_bus((struct libusb_device *)&vhci_aoa_2d00) == 2u,
          "real-libusb: removing /tmp/avh-bypass re-enables bus 2 mapping");

    dlclose(h);
    printf("  [REAL-LIBUSB] passed=%d failed=%d\n", g_pass, g_fail);
    return g_fail ? 1 : 0;
}

/* ==================== Mode 3: Full Mock Suite (linked against mock .so) ==================== */

#ifdef AVH_TEST_WITH_MOCK_SO

extern void mock_usb_reset(void);
extern struct libusb_device *mock_usb_add(uint8_t bus, uint8_t port, uint8_t addr,
                                          uint8_t cls, uint16_t vid, uint16_t pid);
extern void mock_usb_mutate(struct libusb_device *dev, uint8_t bus, uint8_t port,
                            uint8_t addr, uint8_t cls, uint16_t vid, uint16_t pid);
extern int  mock_pipe_enabled_mask(void);

extern uint8_t libusb_get_bus_number(struct libusb_device *dev);
extern uint8_t libusb_get_port_number(struct libusb_device *dev);
extern long    libusb_get_device_list(struct libusb_context *ctx,
                                      struct libusb_device ***list);
extern void    _ZN7android13PipeTransport13enableUsbPortEi(void *self, int port_mask);

static int run_mock_libusb_tests(void) {
    check_ld_preload_stripped("libavh_aap_bus.so");
    (void)unlink(AVH_TEST_BYPASS);

    /* Case 1: Bus 1 has physical phone, Bus 2 has ONLY root hub -> virtual AOA maps to 2 */
    mock_usb_reset();
    struct libusb_device *hub1   = mock_usb_add(1u, 0u, 1u, 0x09u, 0x1d6bu, 0x0002u);
    struct libusb_device *phys1  = mock_usb_add(1u, 1u, 2u, 0x00u, 0x05acu, 0x12a8u);
    struct libusb_device *hub2   = mock_usb_add(2u, 0u, 1u, 0x09u, 0x1d6bu, 0x0002u);
    struct libusb_device *vhub3  = mock_usb_add(3u, 0u, 1u, 0x09u, 0x1d6bu, 0x0002u);
    struct libusb_device *vother = mock_usb_add(3u, 1u, 2u, 0x00u, 0x046du, 0xc52bu);
    struct libusb_device *vaoa0  = mock_usb_add(3u, 1u, 3u, 0x00u, 0x18d1u, 0x2d00u);
    struct libusb_device *vaoa5  = mock_usb_add(4u, 0u, 2u, 0x00u, 0x18d1u, 0x2d05u);

    struct libusb_device **devs = NULL;
    long n = libusb_get_device_list(NULL, &devs);
    CHECK(n == 7 && devs != NULL, "libusb_get_device_list returned all 7 devices");

    CHECK(libusb_get_bus_number(hub1)   == 1u, "bus 1 root hub untouched");
    CHECK(libusb_get_bus_number(phys1)  == 1u, "bus 1 physical iPhone untouched");
    CHECK(libusb_get_bus_number(hub2)   == 2u, "bus 2 root hub untouched");
    CHECK(libusb_get_bus_number(vhub3)  == 3u, "bus 3 vhci root hub untouched");
    CHECK(libusb_get_port_number(vhub3) == 0u, "bus 3 vhci root hub port stays 0");
    CHECK(libusb_get_bus_number(vother) == 3u, "bus 3 non-AOA device untouched");
    CHECK(libusb_get_bus_number(vaoa0)  == 2u, "bus 3 AOA 2d00 maps to bus 2 (bus 2 free)");
    CHECK(libusb_get_bus_number(vaoa5)  == 2u, "bus 4 AOA 2d05 maps to bus 2 (bus 2 free)");
    CHECK(libusb_get_port_number(vaoa0) == 1u, "bus 3 AOA port 1 preserved");
    CHECK(libusb_get_port_number(vaoa5) == 1u, "bus 4 AOA port 0 promoted to 1");

    /* Case 2: Bus 2 occupied by AIC 88M80 Wi-Fi dongle (a69c:8d81) -> new virtual AOA maps to 1 */
    mock_usb_reset();
    (void)mock_usb_add(1u, 0u, 1u, 0x09u, 0x1d6bu, 0x0002u);
    (void)mock_usb_add(2u, 0u, 1u, 0x09u, 0x1d6bu, 0x0002u);
    struct libusb_device *aic2   = mock_usb_add(2u, 1u, 2u, 0x00u, 0xa69cu, 0x8d81u);
    struct libusb_device *vaoa_b = mock_usb_add(3u, 1u, 2u, 0x00u, 0x18d1u, 0x2d01u);

    /* Ensure vaoa_b is a distinct pointer or fresh cache slot: */
    n = libusb_get_device_list(NULL, &devs);
    CHECK(n == 4, "bus 2 occupied list has 4 devices");
    _ZN7android13PipeTransport13enableUsbPortEi(NULL, 2);
    CHECK(libusb_get_bus_number(aic2) == 1u, "AIC 88M80 hidden while port 2 is searched");
    _ZN7android13PipeTransport13enableUsbPortEi(NULL, 1);
    CHECK(libusb_get_bus_number(aic2) == 2u, "AIC 88M80 hidden while port 1 is searched");
    CHECK(libusb_get_port_number(aic2) == 0u, "AIC 88M80 counts as an internal port");
    struct libusb_device *aic_disk = mock_usb_add(1u, 1u, 9u, 0x00u, 0x1111u, 0x1111u);
    CHECK(libusb_get_bus_number(aic_disk) == 2u && libusb_get_port_number(aic_disk) == 0u,
          "the adapter's storage mode is hidden too");
    _ZN7android13PipeTransport13enableUsbPortEi(NULL, 0);

    /* Mutate vaoa_b pointer slot after evicting old cached entry via bus 1 then back to 3 */
    struct libusb_device *vaoa_fresh = mock_usb_add(3u, 1u, 3u, 0x00u, 0x18d1u, 0x2d04u);
    (void)vaoa_b;
    uint8_t mapped_when_b2_occ = libusb_get_bus_number(vaoa_fresh);
    CHECK(mapped_when_b2_occ == 1u,
          "virtual AOA maps to bus 1 when bus 2 is occupied by AIC 88M80");

    /* Case 3: Consistency across disconnect even if bus 2 occupancy flips mid-session */
    mock_usb_mutate(aic2, 1u, 1u, 2u, 0x00u, 0xa69cu, 0x8d81u); /* bus 2 now empty */
    (void)libusb_get_device_list(NULL, &devs);
    CHECK(libusb_get_bus_number(vaoa_fresh) == 1u,
          "cached virtual AOA keeps bus 1 on disconnect even after bus 2 frees");

    /* Case 4: Pointer reuse safety (cached bus-3 pointer reused as physical bus-2 or non-AOA) */
    mock_usb_mutate(vaoa_fresh, 2u, 1u, 3u, 0x00u, 0x18d1u, 0x2d00u);
    CHECK(libusb_get_bus_number(vaoa_fresh) == 2u,
          "reused pointer now on physical bus 2 returns real bus 2");
    mock_usb_mutate(vaoa_fresh, 3u, 1u, 3u, 0x00u, 0x1234u, 0x5678u);
    CHECK(libusb_get_bus_number(vaoa_fresh) == 3u,
          "reused pointer now non-AOA on bus 3 returns real bus 3");

    /* Case 5: Full PipeTransport::enableUsbPort(1) & (2) simulation */
    struct libusb_device *vaoa_pt = mock_usb_add(3u, 1u, 4u, 0x00u, 0x18d1u, 0x2d00u);
    _ZN7android13PipeTransport13enableUsbPortEi(NULL, 1);
    CHECK(mock_pipe_enabled_mask() == 1, "forwarded enableUsbPort(1) to PipeTransport");
    uint8_t pt_bus1 = libusb_get_bus_number(vaoa_pt);
    CHECK(pt_bus1 == 1u && (mock_pipe_enabled_mask() & pioneer_convert_port_to_type(pt_bus1)) != 0,
          "PipeTransport USB1 enabled -> virtual AOA passes isEnabledUsbPort(1)");

    _ZN7android13PipeTransport13enableUsbPortEi(NULL, 2);
    CHECK(mock_pipe_enabled_mask() == 2, "forwarded enableUsbPort(2) to PipeTransport");
    uint8_t pt_bus2 = libusb_get_bus_number(vaoa_pt);
    CHECK(pt_bus2 == 2u && (mock_pipe_enabled_mask() & pioneer_convert_port_to_type(pt_bus2)) != 0,
          "PipeTransport USB2 enabled -> virtual AOA passes isEnabledUsbPort(2)");

    /* Case 6: PID boundary check (0x2cff and 0x2d06 are NOT AOA) */
    struct libusb_device *not_aoa_lo = mock_usb_add(3u, 1u, 5u, 0x00u, 0x18d1u, 0x2cffu);
    struct libusb_device *not_aoa_hi = mock_usb_add(3u, 1u, 6u, 0x00u, 0x18d1u, 0x2d06u);
    CHECK(libusb_get_bus_number(not_aoa_lo) == 3u, "18d1:2cff outside AOA range untouched");
    CHECK(libusb_get_bus_number(not_aoa_hi) == 3u, "18d1:2d06 outside AOA range untouched");

    /* Case 7: /tmp/avh-bypass kill-switch */
    touch_file(AVH_TEST_BYPASS, "");
    CHECK(libusb_get_bus_number(vaoa_pt) == 3u,
          "/tmp/avh-bypass makes virtual AOA return raw bus 3");
    CHECK(pioneer_convert_port_to_type(libusb_get_bus_number(vaoa_pt)) == 0xff,
          "without mapping, Pioneer convertPortNumberToType(3) returns 255");
    (void)unlink(AVH_TEST_BYPASS);
    CHECK(libusb_get_bus_number(vaoa_pt) == 2u,
          "removing /tmp/avh-bypass restores mapped bus 2");

    printf("  [MOCK-LIBUSB] passed=%d failed=%d\n", g_pass, g_fail);
    return g_fail ? 1 : 0;
}
#endif

/* ==================== Mode 4: AirPlay Interface Shim Test ==================== */

#ifdef AVH_TEST_AIRPLAY
extern int  AirPlayReceiverServerControl(void *inServer, uint32_t inFlags,
                                         const void *inCommand, const void *inQualifier,
                                         const void *inParams, void *outResponse);
extern int  AirPlayReceiverServerSetProperty(void *inServer, uint32_t inFlags,
                                             const void *inProperty, const void *inQualifier,
                                             const void *inValue);
extern void *CFStringCreateWithCString(const void *alloc, const char *cStr, uint32_t enc);
extern void  CFRelease(const void *cf);
extern const char *mock_airplay_last_iface(void);
extern int         mock_airplay_set_calls(void);
extern int         mock_airplay_ctrl_calls(void);
extern void        mock_airplay_reset(void);

static int run_airplay_tests(void) {
    check_ld_preload_stripped("libavh_airplay_iface.so");
    (void)unlink(AVH_TEST_BYPASS);
    (void)unlink(AVH_TEST_CARPLAY_IFACE_PATH);

    int fake_server = 0x1234;
    void *cmd_start = CFStringCreateWithCString(NULL, "startServer", 0x08000100u);
    void *cmd_stop  = CFStringCreateWithCString(NULL, "stopServer",  0x08000100u);
    void *key_iface = CFStringCreateWithCString(NULL, "interfaceName", 0x08000100u);
    void *val_usb0  = CFStringCreateWithCString(NULL, "usb0", 0x08000100u);

    /* 1. No trigger file -> wired USB CarPlay completely untouched */
    mock_airplay_reset();
    CHECK(AirPlayReceiverServerControl(&fake_server, 1u, cmd_start, NULL, NULL, NULL) == 0,
          "airplay: startServer without trigger file succeeds");
    CHECK(mock_airplay_ctrl_calls() == 1 && mock_airplay_set_calls() == 0,
          "airplay: no interfaceName injected when trigger file absent");
    CHECK(AirPlayReceiverServerSetProperty(&fake_server, 0u, key_iface, NULL, val_usb0) == 0,
          "airplay: SetProperty(usb0) passes through when trigger file absent");
    CHECK(strcmp(mock_airplay_last_iface(), "usb0") == 0,
          "airplay: usb0 preserved verbatim when trigger file absent");

    /* 2. Trigger file names active interface "lo" -> startServer pins "lo", usb0 rewritten to "lo" */
    mock_airplay_reset();
    touch_file(AVH_TEST_CARPLAY_IFACE_PATH, "lo\n");
    CHECK(AirPlayReceiverServerControl(&fake_server, 1u, cmd_start, NULL, NULL, NULL) == 0,
          "airplay: startServer with active trigger file succeeds");
    CHECK(mock_airplay_set_calls() == 1 && strcmp(mock_airplay_last_iface(), "lo") == 0,
          "airplay: startServer injected interfaceName=lo");

    /* stopServer does NOT inject interfaceName */
    mock_airplay_reset();
    CHECK(AirPlayReceiverServerControl(&fake_server, 1u, cmd_stop, NULL, NULL, NULL) == 0,
          "airplay: stopServer succeeds");
    CHECK(mock_airplay_set_calls() == 0,
          "airplay: stopServer does not inject interfaceName");

    /* SetProperty("interfaceName", "usb0") rewritten to "lo" */
    mock_airplay_reset();
    CHECK(AirPlayReceiverServerSetProperty(&fake_server, 0u, key_iface, NULL, val_usb0) == 0,
          "airplay: SetProperty(usb0) rewritten when trigger active");
    CHECK(strcmp(mock_airplay_last_iface(), "lo") == 0,
          "airplay: usb0 rewritten to lo");

    /* 3. Trigger file names non-existent interface -> safe pass-through */
    mock_airplay_reset();
    touch_file(AVH_TEST_CARPLAY_IFACE_PATH, "no_such_if99\n");
    CHECK(AirPlayReceiverServerControl(&fake_server, 1u, cmd_start, NULL, NULL, NULL) == 0,
          "airplay: startServer ignores non-existent interface safely");
    CHECK(mock_airplay_set_calls() == 0,
          "airplay: non-existent interface does not call SetProperty");

    /* 4. /tmp/avh-bypass disables override */
    mock_airplay_reset();
    touch_file(AVH_TEST_CARPLAY_IFACE_PATH, "lo\n");
    touch_file(AVH_TEST_BYPASS, "");
    CHECK(AirPlayReceiverServerControl(&fake_server, 1u, cmd_start, NULL, NULL, NULL) == 0,
          "airplay: startServer under /tmp/avh-bypass succeeds");
    CHECK(mock_airplay_set_calls() == 0,
          "airplay: /tmp/avh-bypass suppresses interfaceName injection");

    (void)unlink(AVH_TEST_BYPASS);
    (void)unlink(AVH_TEST_CARPLAY_IFACE_PATH);
    CFRelease(cmd_start);
    CFRelease(cmd_stop);
    CFRelease(key_iface);
    CFRelease(val_usb0);

    printf("  [AIRPLAY-IFACE] passed=%d failed=%d\n", g_pass, g_fail);
    return g_fail ? 1 : 0;
}
#endif

int main(int argc, char **argv) {
    for (int i = 1; i < argc; ++i) {
        if (strcmp(argv[i], "--real-libusb") == 0) {
            return run_real_libusb_tests();
        }
#ifdef AVH_TEST_AIRPLAY
        if (strcmp(argv[i], "--airplay") == 0) {
            return run_airplay_tests();
        }
#endif
    }
#ifdef AVH_TEST_WITH_MOCK_SO
    return run_mock_libusb_tests();
#elif defined(AVH_TEST_AIRPLAY)
    return run_airplay_tests();
#else
    return run_real_libusb_tests();
#endif
}

#endif /* !AVH_BUILD_MOCK_LIBUSB && !AVH_BUILD_MOCK_AIRPLAY */
