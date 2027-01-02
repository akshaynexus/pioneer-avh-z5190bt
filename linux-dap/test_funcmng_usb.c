/*
 * test_funcmng_usb.c - Host + ARM verification for funcmng USB udev/libusb
 *                      hiding of AIC8800D80 and virtual AOA port mapping.
 */
#include "avh_dap_sys.h"

struct udev_monitor { int dummy; };

struct udev_device {
    const char *subsystem;
    const char *devtype;
    const char *action;
    const char *syspath;
    const char *sysname;
    const char *busnum;
    const char *vid;
    const char *pid;
    const char *product;
    struct udev_device *parent;
    int unref_count;
};

struct libusb_device {
    uint8_t bus;
    uint8_t port;
    uint16_t vid;
    uint16_t pid;
};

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

#ifdef AVH_BUILD_MOCK_FUNCMNG_USB

static struct udev_device *g_next_dev = NULL;

AVH_EXPORT void mock_set_next_udev(struct udev_device *dev) { g_next_dev = dev; }

AVH_EXPORT struct udev_device *udev_monitor_receive_device(struct udev_monitor *mon) {
    (void)mon;
    struct udev_device *d = g_next_dev;
    g_next_dev = NULL;
    return d;
}

AVH_EXPORT struct udev_device *udev_device_unref(struct udev_device *dev) {
    if (dev) dev->unref_count++;
    return NULL;
}

AVH_EXPORT struct udev_device *udev_device_get_parent_with_subsystem_devtype(
    struct udev_device *dev, const char *sub, const char *dt) {
    (void)sub;
    (void)dt;
    return dev ? dev->parent : NULL;
}

AVH_EXPORT const char *udev_device_get_sysattr_value(struct udev_device *dev, const char *attr) {
    if (!dev || !attr) return NULL;
    if (strcmp(attr, "busnum") == 0) return dev->busnum;
    if (strcmp(attr, "idVendor") == 0) return dev->vid;
    if (strcmp(attr, "idProduct") == 0) return dev->pid;
    return NULL;
}

AVH_EXPORT const char *udev_device_get_property_value(struct udev_device *dev, const char *key) {
    if (!dev || !key) return NULL;
    if (strcmp(key, "PRODUCT") == 0) return dev->product;
    return NULL;
}

AVH_EXPORT const char *udev_device_get_syspath(struct udev_device *dev) {
    return dev ? dev->syspath : NULL;
}

AVH_EXPORT const char *udev_device_get_sysname(struct udev_device *dev) {
    return dev ? dev->sysname : NULL;
}

AVH_EXPORT const char *udev_device_get_action(struct udev_device *dev) {
    return dev ? dev->action : NULL;
}

AVH_EXPORT const char *udev_device_get_subsystem(struct udev_device *dev) {
    return dev ? dev->subsystem : NULL;
}

AVH_EXPORT const char *udev_device_get_devtype(struct udev_device *dev) {
    return dev ? dev->devtype : NULL;
}

AVH_EXPORT uint8_t libusb_get_bus_number(struct libusb_device *dev) {
    return dev ? dev->bus : 0u;
}

AVH_EXPORT int libusb_get_port_numbers(struct libusb_device *dev, uint8_t *ports, int len) {
    if (!dev || !ports || len <= 0) return 0;
    ports[0] = dev->port;
    return 1;
}

AVH_EXPORT int libusb_get_device_descriptor(struct libusb_device *dev,
                                            struct libusb_device_descriptor *desc) {
    if (!dev || !desc) return -1;
    memset(desc, 0, sizeof(*desc));
    desc->bLength = sizeof(*desc);
    desc->idVendor = dev->vid;
    desc->idProduct = dev->pid;
    return 0;
}

#else

extern void mock_set_next_udev(struct udev_device *dev);
extern struct udev_device *udev_monitor_receive_device(struct udev_monitor *mon);
extern const char *udev_device_get_sysattr_value(struct udev_device *dev, const char *attr);
extern const char *udev_device_get_sysname(struct udev_device *dev);
extern uint8_t libusb_get_bus_number(struct libusb_device *dev);
extern int libusb_get_port_numbers(struct libusb_device *dev, uint8_t *ports, int len);

static int fails = 0;
#define CHECK(cond, msg) do { \
    if (!(cond)) { printf("FAIL: %s (line %d)\n", msg, __LINE__); fails++; } \
} while (0)

int main(void) {
    struct udev_monitor mon = {0};

    /* 1. AIC8800D80 storage 1111:1111 + child block + a69c:8d80 + a69c:8d81 hidden */
    struct udev_device aic_stor = {
        .subsystem = "usb", .devtype = "usb_device", .action = "add",
        .syspath = "/sys/devices/ehci/usb1/1-1", .sysname = "1-1",
        .busnum = "1", .vid = "1111", .pid = "1111", .product = "1111/1111/100"
    };
    mock_set_next_udev(&aic_stor);
    CHECK(udev_monitor_receive_device(&mon) == NULL, "1111:1111 add hidden");
    CHECK(aic_stor.unref_count == 1, "1111:1111 unref called");
    CHECK(strcmp(udev_device_get_sysattr_value(&aic_stor, "busnum"), "99") == 0,
          "1111:1111 boot enumerate busnum=99");

    struct udev_device aic_blk = {
        .subsystem = "block", .devtype = "disk", .action = "add",
        .syspath = "/sys/devices/ehci/usb1/1-1/1-1:1.0/host0/block/sda",
        .sysname = "sda", .parent = &aic_stor
    };
    mock_set_next_udev(&aic_blk);
    CHECK(udev_monitor_receive_device(&mon) == NULL, "1111:1111 child block hidden");
    CHECK(aic_blk.unref_count == 1, "child block unref called");

    struct udev_device aic_wifi = {
        .subsystem = "usb", .devtype = "usb_device", .action = "add",
        .syspath = "/sys/devices/ehci/usb1/1-1", .sysname = "1-1",
        .busnum = "1", .vid = "a69c", .pid = "8d81", .product = "a69c/8d81/100"
    };
    mock_set_next_udev(&aic_wifi);
    CHECK(udev_monitor_receive_device(&mon) == NULL, "a69c:8d81 add hidden");

    struct udev_device aic_rm = {
        .subsystem = "usb", .devtype = "usb_device", .action = "remove",
        .syspath = "/sys/devices/ehci/usb1/1-1", .sysname = "1-1",
        .product = "a69c/8d81/100"
    };
    mock_set_next_udev(&aic_rm);
    CHECK(udev_monitor_receive_device(&mon) == NULL, "a69c:8d81 remove hidden");

    /* 2. Virtual AOA phone (18d1:2d01) on vhci_hcd bus 3 maps to bus 1 / port 0 / 1-1 */
    struct udev_device vaoa_add = {
        .subsystem = "usb", .devtype = "usb_device", .action = "add",
        .syspath = "/sys/devices/platform/vhci_hcd/usb3/3-1", .sysname = "3-1",
        .busnum = "3", .vid = "18d1", .pid = "2d01", .product = "18d1/2d01/223"
    };
    mock_set_next_udev(&vaoa_add);
    CHECK(udev_monitor_receive_device(&mon) == &vaoa_add, "virtual AOA add passed through");
    CHECK(strcmp(udev_device_get_sysattr_value(&vaoa_add, "busnum"), "1") == 0,
          "virtual AOA busnum mapped to 1");
    CHECK(strcmp(udev_device_get_sysname(&vaoa_add), "1-1") == 0,
          "virtual AOA sysname mapped to 1-1");

    struct libusb_device usb_vaoa = { .bus = 3u, .port = 2u, .vid = 0x18d1u, .pid = 0x2d01u };
    struct libusb_device usb_aic  = { .bus = 1u, .port = 1u, .vid = 0xa69cu, .pid = 0x8d81u };
    struct libusb_device usb_hub  = { .bus = 3u, .port = 0u, .vid = 0x1d6bu, .pid = 0x0002u };
    uint8_t ports[7] = {0};
    CHECK(libusb_get_bus_number(&usb_vaoa) == 1u, "libusb virtual AOA bus mapped to 1");
    CHECK(libusb_get_port_numbers(&usb_vaoa, ports, 7) == 1 && ports[0] == 1u,
          "libusb virtual AOA port_numbers mapped to [1]");
    CHECK(libusb_get_bus_number(&usb_aic) == 99u, "libusb AIC Wi-Fi hidden on bus 99");
    CHECK(libusb_get_bus_number(&usb_hub) == 3u, "libusb vhci root hub untouched");

    /* Virtual AOA remove without sysattrs still maps sysname to 1-1 */
    struct udev_device vaoa_rm = {
        .subsystem = "usb", .devtype = "usb_device", .action = "remove",
        .syspath = "/sys/devices/platform/vhci_hcd/usb3/3-1", .sysname = "3-1",
        .product = "18d1/2d01/223"
    };
    mock_set_next_udev(&vaoa_rm);
    CHECK(udev_monitor_receive_device(&mon) == &vaoa_rm, "virtual AOA remove passed through");
    CHECK(strcmp(udev_device_get_sysname(&vaoa_rm), "1-1") == 0,
          "virtual AOA remove sysname mapped to 1-1");

    /* 3. Real USB flash drive plugged into 1-1 after AIC unplugged passes through */
    struct udev_device flash_add = {
        .subsystem = "usb", .devtype = "usb_device", .action = "add",
        .syspath = "/sys/devices/ehci/usb1/1-1", .sysname = "1-1",
        .busnum = "1", .vid = "0781", .pid = "5583", .product = "781/5583/100"
    };
    mock_set_next_udev(&flash_add);
    CHECK(udev_monitor_receive_device(&mon) == &flash_add, "real flash drive on 1-1 passes");
    CHECK(strcmp(udev_device_get_sysattr_value(&flash_add, "busnum"), "1") == 0,
          "real flash drive busnum=1");

    /* When bus 1 has a real USB device, a new virtual AOA device maps to bus 2 */
    struct udev_device vaoa2 = {
        .subsystem = "usb", .devtype = "usb_device", .action = "add",
        .syspath = "/sys/devices/platform/vhci_hcd/usb3/3-2", .sysname = "3-2",
        .busnum = "3", .vid = "18d1", .pid = "2d00", .product = "18d1/2d00/223"
    };
    mock_set_next_udev(&vaoa2);
    CHECK(udev_monitor_receive_device(&mon) == &vaoa2, "virtual AOA2 passed");
    CHECK(strcmp(udev_device_get_sysattr_value(&vaoa2, "busnum"), "2") == 0,
          "virtual AOA2 falls back to bus 2 when bus 1 has real device");
    CHECK(strcmp(udev_device_get_sysname(&vaoa2), "2-1") == 0,
          "virtual AOA2 sysname falls back to 2-1");
    CHECK(libusb_get_bus_number(&usb_vaoa) == 2u, "libusb virtual AOA bus follows bus 2");

    /* 4. Bypass file restores raw behavior */
    int fd = open("./fm-bypass", O_WRONLY | O_CREAT | O_TRUNC, 0600);
    CHECK(fd >= 0, "create bypass file");
    if (fd >= 0) close(fd);
    mock_set_next_udev(&aic_wifi);
    CHECK(udev_monitor_receive_device(&mon) == &aic_wifi, "bypass disables AIC hiding");
    CHECK(libusb_get_bus_number(&usb_vaoa) == 3u, "bypass restores raw virtual AOA bus 3");
    CHECK(libusb_get_bus_number(&usb_aic) == 1u, "bypass restores raw AIC bus 1");
    unlink("./fm-bypass");

    if (fails) return 1;
    printf("test_funcmng_usb: PASS\n");
    return 0;
}
#endif
