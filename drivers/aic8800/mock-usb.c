// Host-independent usbfs fixture for the actual ARM executable via LD_PRELOAD.
// No host USB devices are opened. The third path digit selects a test case.
#include <asm/ioctl.h>
#include <linux/usbdevice_fs.h>
extern int write(int, const void *, unsigned);
extern void _exit(int) __attribute__((noreturn));
extern int strcmp(const char *, const char *);
extern void *memcpy(void *, const void *, unsigned);

static char scenario;
static int phase;
#define REQUIRE(x) do { if (!(x)) _exit(90 + phase); } while (0)

int open(const char *name, int flags, ...)
{
    (void)flags;
    scenario = name[15];
    return 42;
}

int read(int fd, void *out, unsigned n)
{
    unsigned char raw[] = {
        18,1,0,2,0,0,0,64,0x11,0x11,0x11,0x11,0,1,1,2,0,1,
        9,2,32,0,1,1,0,128,50,
        9,4,3,0,2,8,6,0x50,0,
        7,5,4,2,0,2,0, 7,5,0x85,2,0,2,0
    };
    REQUIRE(fd == 42 && n >= sizeof(raw));
    if (scenario == '2') raw[8] = 0x12;
    if (scenario == '3') raw[31] = 0;
    if (scenario == '4') raw[32] = 3;
    memcpy(out, raw, sizeof(raw));
    return sizeof(raw);
}

int ioctl(int fd, unsigned long req, void *ptr)
{
    REQUIRE(fd == 42);
    if (req == USBDEVFS_CONTROL) {
        struct usbdevfs_ctrltransfer *ctrl = ptr;
        unsigned char *b = ctrl->data;
        const char *s = phase == 0 ? "\x09" : phase == 1 ? "AIC" :
                        scenario == '5' ? "other" : "88M80";
        REQUIRE(ctrl->wValue == 0x300 + phase && ctrl->bRequest == 6);
        REQUIRE(ctrl->wIndex == (phase ? 0x409 : 0));
        int i = 2;
        while (*s) {
            b[i++] = *s++;
            b[i++] = phase ? 0 : 4;
        }
        b[0] = i;
        b[1] = 3;
        phase++;
        // The real adapter returns bytes past bLength for its name strings.
        if (phase == 1) return i;
        for (int pad = i; pad < 36; ++pad) b[pad] = 0;
        return 36;
    }
    if (req == USBDEVFS_GETDRIVER) {
        struct usbdevfs_getdriver *d = ptr;
        REQUIRE(phase++ == 3 && d->interface == 3);
        memcpy(d->driver, scenario == '6' ? "other-owner" : "usb-storage", 12);
        return 0;
    }
    if (req == USBDEVFS_DISCONNECT_CLAIM) {
        struct usbdevfs_disconnect_claim *c = ptr;
        REQUIRE(phase++ == 4 && c->interface == 3 && !strcmp(c->driver, "usb-storage"));
        REQUIRE(c->flags == USBDEVFS_DISCONNECT_CLAIM_IF_DRIVER);
        return 0;
    }
    if (req == USBDEVFS_BULK) {
        struct usbdevfs_bulktransfer *b = ptr;
        REQUIRE(phase >= 5 && phase <= 8 && b->timeout && b->timeout <= 1000);
        if (phase++ % 2) {
            REQUIRE(b->ep == 4 && b->len == 31);
            if (scenario == '7') return 1;
            return write(1, b->data, b->len);
        }
        REQUIRE(b->ep == 0x85 && b->len == 13);
        return phase == 9 ? -1 : 13;
    }
    if (req == USBDEVFS_RELEASEINTERFACE) {
        REQUIRE(phase == (scenario == '7' ? 6 : 9) && *(unsigned *)ptr == 3);
        phase = 10;
        return 0;
    }
    if (req == USBDEVFS_IOCTL) {
        struct usbdevfs_ioctl *op = ptr;
        REQUIRE(phase == 10 && op->ifno == 3 && op->ioctl_code == USBDEVFS_CONNECT);
        return write(1, "restored", 8);
    }
    _exit(89);
}

unsigned sleep(unsigned seconds)
{
    REQUIRE(phase == 9 && seconds == 1);
    return 0;
}
