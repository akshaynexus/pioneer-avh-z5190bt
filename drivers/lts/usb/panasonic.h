/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef AVH_PANASONIC_H
#define AVH_PANASONIC_H

#include <linux/interrupt.h>
#include <linux/ioport.h>
#include <linux/usb/gadget.h>

/* Offsets in the 256-byte device controller window in the 8.11 module. */
enum {
	P_CTRL = 0x00, P_STATUS = 0x04, P_INTR = 0x08, P_ADDR = 0x10, P_FRAME = 0x14,
	P_EP0 = 0x18, P_INDEX = 0x1c, P_MODE = 0x40, P_EP_RESET = 0x44,
	P_IN = 0x48, P_OUT = 0x4c, P_COUNT = 0x50, P_SIZE = 0x60,
	P_START = 0x64, P_DMA_FIFO0 = 0x80, P_DMA_FIFO1 = 0x90, P_FIFO = 0xc0,
};

#define PAN_DMA_RESET	BIT(4)
#define PAN_DMA_STATUS	0x08
#define PAN_DMA_READ	0x0c
#define PAN_RESET	BIT(15)
#define PAN_RESUME	BIT(14)
#define PAN_SUSPEND	BIT(13)
#define PAN_EVENT12	BIT(12)
/* The 8.11 IRQ loop uses tst r3, #255 at .text+0x47cc. */
#define PAN_EP_IRQS	GENMASK(7, 0)

/* Register callbacks run under the controller lock. An optional kick
 * schedules service when the FIFO was already ready at queue time.
 */
struct pan_bus {
	void *ctx;
	u32 (*read)(void *ctx, unsigned int reg);
	void (*write)(void *ctx, unsigned int reg, u32 val);
	int (*push_aligned)(void *ctx, unsigned int fifo, const u8 *data, unsigned int len);
	void (*kick)(void *ctx);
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
	atomic_t allocated_requests;
	struct pan_ep eps[9];
	u8 address;
	int last_error;
	enum { PAN_IDLE, PAN_TX, PAN_TX_END, PAN_KICK, PAN_RX } phase;
	enum usb_device_state resume_state;
	bool remote_wakeup, suspended;
};

extern const struct resource pan_resources[2][6];

int pan_init(struct pan_dev *dev, struct pan_bus bus, struct usb_gadget_driver *driver);
void pan_service_ready(struct pan_dev *dev);
int pan_start(struct usb_gadget *g, struct usb_gadget_driver *driver);
int pan_stop(struct usb_gadget *g);
int pan_lab_init(void);
void pan_lab_exit(void);
int pan_lab_cancel_out(struct pan_dev *d, unsigned long id);
irqreturn_t pan_irq(int irq, void *data);

#endif
