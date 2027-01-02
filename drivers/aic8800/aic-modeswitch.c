// SPDX-License-Identifier: GPL-2.0-only
// One usbfs node supplied by avh-wifi-setup.sh. Recheck identity on the open
// descriptor before touching the interface, even if the bus address was reused.
#include <asm/fcntl.h>
#include <asm/ioctl.h>
#include <linux/usb/ch9.h>
#include <linux/usbdevice_fs.h>

extern int open(const char *, int, ...);
extern int read(int, void *, unsigned);
extern int ioctl(int, unsigned long, ...);
extern int strcmp(const char *, const char *);
extern int strncmp(const char *, const char *, unsigned);
extern unsigned sleep(unsigned);

// The pinned compiler has no crt or libc headers. Use the ARM process entry
// stack directly, and let glibc's _exit close the one descriptor.
__asm__(".text\n.arm\n.global _start\n.type _start,%function\n_start:\n"
        "ldr r0,[sp]\nadd r1,sp,#4\nbl main\nb _exit\n");

static int usb_string(int fd, unsigned id, unsigned lang, unsigned char *s)
{
    struct usbdevfs_ctrltransfer ctrl = {
        USB_DIR_IN, USB_REQ_GET_DESCRIPTOR, (USB_DT_STRING << 8) | id,
        lang, 128, 800, s
    };
    int n = ioctl(fd, USBDEVFS_CONTROL, &ctrl);
    // AIC 88M80 returns bytes past bLength. Like the kernel, stop at bLength.
    return n >= 4 && s[0] >= 4 && s[0] <= n && s[1] == USB_DT_STRING ? s[0] : 0;
}

static int matches(int fd, unsigned id, unsigned lang, const char *name)
{
    unsigned char buf[128];
    int i = 2, n = usb_string(fd, id, lang, buf);
    for (; i + 1 < n && *name; i += 2)
        if (buf[i] != *name++ || buf[i + 1])
            return 0;
    return i == n && !*name;
}

static int identify(int fd, unsigned *in, unsigned *out)
{
    unsigned char buf[512] = {0}, lang[128];
    const struct usb_device_descriptor *dev = (void *)buf;
    const struct usb_config_descriptor *cfg = (void *)(buf + USB_DT_DEVICE_SIZE);
    int n = read(fd, buf, sizeof(buf)), intf = -1;
    unsigned language;
    if (n < USB_DT_DEVICE_SIZE + USB_DT_CONFIG_SIZE ||
        dev->bLength != USB_DT_DEVICE_SIZE || dev->bDescriptorType != USB_DT_DEVICE ||
        dev->idVendor != 0x1111 || dev->idProduct != 0x1111 ||
        dev->bNumConfigurations != 1 || cfg->bNumInterfaces != 1 ||
        cfg->bDescriptorType != USB_DT_CONFIG || cfg->bLength != USB_DT_CONFIG_SIZE ||
        USB_DT_DEVICE_SIZE + cfg->wTotalLength != n)
        return -1;
    for (int i = USB_DT_DEVICE_SIZE + USB_DT_CONFIG_SIZE; i < n; i += buf[i]) {
        if (i + 2 > n || buf[i] < 2 || i + buf[i] > n)
            return -1;
        if (buf[i + 1] == USB_DT_INTERFACE) {
            const struct usb_interface_descriptor *iface = (void *)(buf + i);
            if (intf >= 0 || buf[i] < USB_DT_INTERFACE_SIZE || iface->bAlternateSetting ||
                iface->bNumEndpoints != 2 || iface->bInterfaceClass != USB_CLASS_MASS_STORAGE ||
                iface->bInterfaceProtocol != 0x50) // bulk-only transport
                return -1;
            intf = iface->bInterfaceNumber;
        } else if (buf[i + 1] == USB_DT_ENDPOINT) {
            const struct usb_endpoint_descriptor *ep = (void *)(buf + i);
            if (intf < 0 || buf[i] < USB_DT_ENDPOINT_SIZE || !usb_endpoint_xfer_bulk(ep) ||
                !usb_endpoint_num(ep))
                return -1;
            unsigned *dir = usb_endpoint_dir_in(ep) ? in : out;
            if (*dir)
                return -1;
            *dir = ep->bEndpointAddress;
        }
    }
    if (!*in || !*out)
        return -1;
    if (!usb_string(fd, 0, 0, lang))
        return -2;
    language = lang[2] | (lang[3] << 8);
    return matches(fd, dev->iManufacturer, language, "AIC") &&
           matches(fd, dev->iProduct, language, "88M80") ? intf : -2;
}

int main(int argc, char **argv)
{
    unsigned in = 0, out = 0;
    struct usbdevfs_getdriver old = {0};
    struct usbdevfs_disconnect_claim claim = {
        .flags = USBDEVFS_DISCONNECT_CLAIM_IF_DRIVER, .driver = "usb-storage"
    };
    unsigned char cbw[31] = {
        'U', 'S', 'B', 'C', 0x87, 0x65, 0x43, 0x21, [14] = 0x10, [15] = 0xfd
    };
    unsigned char csw[13];
    if (argc != 2 || strncmp(argv[1], "/dev/bus/usb/", 13))
        return 2;
    const char *p = argv[1] + 13;
    for (int i = 0; i < 7; i++)
        if (i == 3 ? p[i] != '/' : p[i] < '0' || p[i] > '9')
            return 2;
    if (p[7])
        return 2;
    int fd = open(argv[1], O_RDWR | O_NOFOLLOW);
    if (fd < 0)
        return 3;
    int intf = identify(fd, &in, &out);
    if (intf < 0)
        return intf == -2 ? 7 : 4; // 4 descriptors, 7 name strings
    old.interface = claim.interface = intf;
    int bound = ioctl(fd, USBDEVFS_GETDRIVER, &old) == 0;
    if ((bound && strcmp(old.driver, "usb-storage")) ||
        ioctl(fd, USBDEVFS_DISCONNECT_CLAIM, &claim) < 0)
        return 5;

    int status = 0;
    for (int cmd = 0xf3; cmd >= 0xf2; --cmd) {
        struct usbdevfs_bulktransfer tx = {out, sizeof(cbw), 1000, cbw};
        struct usbdevfs_bulktransfer rx = {in, sizeof(csw), 1000, csw};
        cbw[30] = cmd;
        if (ioctl(fd, USBDEVFS_BULK, &tx) != sizeof(cbw)) {
            status = 6;
            break;
        }
        // Drain each vendor command's status. The second can disconnect
        // before returning it. Only subsequent enumeration confirms success.
        ioctl(fd, USBDEVFS_BULK, &rx);
    }
    if (bound && !status)
        sleep(1);
    if (ioctl(fd, USBDEVFS_RELEASEINTERFACE, &claim.interface) == 0 && bound) {
        struct usbdevfs_ioctl attach = {intf, USBDEVFS_CONNECT, 0};
        ioctl(fd, USBDEVFS_IOCTL, &attach);
    }
    return status;
}
