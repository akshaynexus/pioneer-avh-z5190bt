/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef AVH_PANASONIC_H
#define AVH_PANASONIC_H

#include <linux/ioport.h>
#include <linux/usb/gadget.h>

/* Offsets in the 256-byte device controller window in the 8.11 module. */
enum {
	P_CTRL = 0x00, P_INTR = 0x08, P_ADDR = 0x10, P_FRAME = 0x14,
	P_EP0 = 0x18, P_INDEX = 0x1c, P_MODE = 0x40, P_EP_RESET = 0x44,
	P_IN = 0x48, P_OUT = 0x4c, P_COUNT = 0x50, P_SIZE = 0x60,
	P_START = 0x64, P_FIFO = 0xc0,
};

/* Only the isolated RAM implementation exists. Device access, DMA mapping,
 * clocks, PHY, ownership of shared resources and interrupts are board work.
 */
struct pan_bus {
	void *ctx;
	u32 (*read)(void *ctx, unsigned int reg);
	void (*write)(void *ctx, unsigned int reg, u32 val);
	int (*push_aligned)(void *ctx, unsigned int fifo, const u8 *data, unsigned int len);
};

struct pan_ep {
	struct usb_ep ep;
	struct pan_dev *dev;
	struct list_head queue;
	unsigned int id, fifo, csr;
	bool active, in, iso, halted, wedged, dma_candidate;
};

struct pan_dev {
	struct usb_gadget gadget;
	struct usb_gadget_driver *driver;
	struct pan_bus bus;
	spinlock_t lock;
	struct pan_ep eps[9];
	u8 address;
	enum { PAN_IDLE, PAN_TX, PAN_TX_END, PAN_KICK, PAN_RX } phase;
	bool remote_wakeup;
};

extern const struct resource pan_resources[2][6];

void pan_init(struct pan_dev *dev, struct pan_bus bus, struct usb_gadget_driver *driver);
int pan_service(struct pan_ep *ep);
int pan_setup(struct pan_dev *dev);

#endif
