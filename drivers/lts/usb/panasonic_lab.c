// SPDX-License-Identifier: GPL-2.0-only
/* Run the actual 6.18 gadget operations against 8.11 ARM outputs in RAM. */
#include <linux/module.h>
#include <linux/of.h>
#include <linux/slab.h>
#include <linux/unaligned.h>
#include "panasonic.h"

static bool vm;
module_param(vm, bool, 0444);
MODULE_PARM_DESC(vm, "Run only the VExpress differential tests");

struct layout_case { u32 ep, size, start, fifo, dma; };
struct resource_case { u32 start, end, flags; };
struct frame_case { u32 raw, expected; };
struct enable_case { int speed, addr, type, max, rc, mode, in, out; };
struct halt_case { int addr, type, status, avail, rc, stalled, flags, clear, resumed, flushed; };
struct setup_case { int high, state, setup[4], speed, csr, reg, address, fifo, in, out, delegated; };
struct packet_case { int max, tx, n, cap, zero, done, actual, status, csr, mask; };
struct ep0_event { int mask, actual, csr, phase, status; };
struct ep0_case { int tx, n, zero, count; struct ep0_event event[4]; };
#include "udc_vectors.h"

struct fixture {
	struct pan_dev dev;
	u32 regs[64];
	u32 size[9], start[9];
	struct usb_endpoint_descriptor desc[9];
	u8 rx[1028], tx[1028], buf[1028];
	unsigned int rxpos, txpos, calls;
	bool delegated;
};

#define CHECK(expr) do { \
	if (!(expr)) { \
		pr_err("AVH-UDC %s vector %u line %d: %s\n", __func__, i, __LINE__, #expr); \
		return -EINVAL; \
	} \
} while (0)

#define REG(f, reg) ((f)->regs[(reg) / 4])
static u32 bus_read(void *ctx, unsigned int reg)
{
	struct fixture *f = ctx;

	if (reg >= P_FIFO && f->rxpos + 2 <= sizeof(f->rx)) {
		REG(f, reg) = get_unaligned_le16(f->rx + f->rxpos);
		f->rxpos += 2;
	}
	return REG(f, reg);
}

static void bus_write(void *ctx, unsigned int reg, u32 value)
{
	struct fixture *f = ctx;

	REG(f, reg) = value;
	if (reg == P_SIZE)
		f->size[REG(f, P_INDEX)] = value;
	if (reg == P_START)
		f->start[REG(f, P_INDEX)] = value;
	if (reg >= P_FIFO && f->txpos + 2 <= sizeof(f->tx)) {
		put_unaligned_le16(value, f->tx + f->txpos);
		f->txpos += 2;
	}
}

static int aligned(void *ctx, unsigned int fifo, const u8 *data, unsigned int bytes)
{
	struct fixture *f = ctx;

	if (bytes % 8 || (fifo != P_FIFO + 8 && fifo != P_FIFO) || bytes > sizeof(f->tx) - f->txpos)
		return -EINVAL;
	memcpy(f->tx + f->txpos, data, bytes);
	f->txpos += bytes;
	return bytes;
}

static int decline(struct usb_gadget *g, const struct usb_ctrlrequest *req)
{
	struct pan_dev *d = container_of(g, struct pan_dev, gadget);

	container_of(d, struct fixture, dev)->delegated = true;
	return -EOPNOTSUPP;
}

static struct usb_gadget_driver test_driver = { .setup = decline };

static void completed(struct usb_ep *ep, struct usb_request *req)
{
	struct fixture *f = req->context;

	f->calls++;
}

static int configure(struct fixture *f, int speed, int addr, int type, int max)
{
	unsigned int id = addr & 15;
	struct pan_ep *p = &f->dev.eps[id];
	struct usb_endpoint_descriptor *desc = &f->desc[id];

	if (p->active && p->ep.ops->disable(&p->ep))
		return -EBUSY;
	f->dev.gadget.speed = speed;
	REG(f, P_MODE) = REG(f, P_IN) = REG(f, P_OUT) = 0;
	*desc = (struct usb_endpoint_descriptor) {
		.bLength = USB_DT_ENDPOINT_SIZE,
		.bDescriptorType = USB_DT_ENDPOINT,
		.bEndpointAddress = addr,
		.bmAttributes = type,
		.wMaxPacketSize = cpu_to_le16(max),
	};
	return p->ep.ops->enable(&p->ep, desc);
}

static int __init endpoint_checks(struct fixture *f)
{
	struct pan_dev *d = &f->dev;
	unsigned int i = 0;

	REG(f, P_INTR) = U32_MAX;
	pan_init(d, (struct pan_bus){f, bus_read, bus_write, aligned}, &test_driver);
	CHECK(REG(f, P_CTRL) == 1 && REG(f, P_INTR) == 0x1001);
	CHECK(d->gadget.ep0->maxpacket == 64 && d->gadget.ep0->maxpacket_limit == 64);
	for (i = 0; i < ARRAY_SIZE(resources); ++i) {
		const struct resource *r = &pan_resources[i / 6][i % 6];

		CHECK(r->start == resources[i].start && r->end == resources[i].end);
		CHECK(r->flags == resources[i].flags);
	}
	for (i = 0; i < ARRAY_SIZE(layout); ++i) {
		const struct layout_case *v = &layout[i];

		CHECK(v->ep == i + 1);
		CHECK(d->eps[v->ep].fifo == v->fifo && d->eps[v->ep].dma_candidate == v->dma);
		CHECK(f->size[v->ep] == v->size && f->start[v->ep] == v->start);
	}
	for (i = 0; i < ARRAY_SIZE(frames); ++i) {
		REG(f, P_FRAME) = frames[i].raw;
		CHECK(d->gadget.ops->get_frame(&d->gadget) == frames[i].expected);
	}
	for (i = 0; i < ARRAY_SIZE(enables); ++i) {
		const struct enable_case *v = &enables[i];

		CHECK(configure(f, v->speed, v->addr, v->type, v->max) == v->rc);
		CHECK(REG(f, P_MODE) == v->mode && REG(f, P_IN) == v->in && REG(f, P_OUT) == v->out);
	}
	for (i = 0; i < ARRAY_SIZE(halts); ++i) {
		const struct halt_case *v = &halts[i];
		struct pan_ep *p = &d->eps[v->addr & 15];
		struct usb_ep *ep = &p->ep;

		CHECK(!configure(f, USB_SPEED_HIGH, v->addr, v->type, 512));
		REG(f, p->csr) = v->status;
		REG(f, P_COUNT) = p->id * 17;
		CHECK(ep->ops->fifo_status(ep) == v->avail);
		CHECK(ep->ops->set_wedge(ep) == v->rc && REG(f, p->csr) == v->stalled);
		CHECK(((p->halted << 4) | (p->wedged << 5)) == v->flags);
		CHECK(ep->ops->set_halt(ep, 0) == v->clear && REG(f, p->csr) == v->resumed);
		ep->ops->fifo_flush(ep);
		CHECK(REG(f, p->csr) == v->flushed);
	}
	for (i = 1; i <= 8; i++) {
		struct usb_ep *ep = &d->eps[i].ep;

		CHECK(!ep->ops->disable(ep));
		CHECK(!d->eps[i].active && !(REG(f, P_INTR) & BIT(i)));
	}
	return 0;
}

static int __init setup_checks(struct fixture *f)
{
	struct pan_dev *d = &f->dev;
	unsigned int i, j;

	for (i = 0; i < ARRAY_SIZE(setups); ++i) {
		const struct setup_case *v = &setups[i];

		CHECK(!configure(f, 3, 1, USB_ENDPOINT_XFER_BULK, 512));
		CHECK(!configure(f, 3, 0x82, USB_ENDPOINT_XFER_BULK, 512));
		d->gadget.speed = USB_SPEED_UNKNOWN;
		d->address = 0;
		d->remote_wakeup = v->state & 2;
		CHECK(!d->gadget.ops->set_selfpowered(&d->gadget, v->state & 1));
		REG(f, P_CTRL) = v->high << 5;
		REG(f, P_ADDR) = 0;
		REG(f, P_EP0) = 1;
		REG(f, P_IN) = (v->state & 1) << 4;
		REG(f, P_OUT) = (v->state >> 1) << 4;
		REG(f, P_COUNT) = 8;
		f->rxpos = f->txpos = 0;
		f->delegated = false;
		for (j = 0; j < 4; ++j)
			put_unaligned_le16(v->setup[j], f->rx + 2 * j);
		CHECK(pan_setup(d) == (v->delegated ? -EOPNOTSUPP : 0));
		CHECK(f->delegated == v->delegated && f->rxpos == 8);
		CHECK(d->gadget.speed == v->speed && REG(f, P_EP0) == v->csr);
		CHECK(REG(f, P_ADDR) == v->reg && d->address == v->address);
		CHECK(REG(f, P_FIFO) == v->fifo);
		CHECK(REG(f, P_IN) == v->in && REG(f, P_OUT) == v->out);
	}
	return 0;
}

static int __init packet_checks(struct fixture *f)
{
	unsigned int i, j;

	for (j = 0; j < sizeof(f->rx); ++j)
		f->rx[j] = j * 13 + 21;
	for (i = 0; i < ARRAY_SIZE(packets); i++) {
		const struct packet_case *v = &packets[i];
		struct pan_ep *p = &f->dev.eps[v->tx ? 2 : 1];
		struct usb_ep *ep = &p->ep;
		struct usb_request *req;
		bool ok;

		CHECK(!configure(f, v->max == 64 ? 2 : 3, v->tx ? 0x82 : 1,
				 USB_ENDPOINT_XFER_BULK, v->max));
		REG(f, p->csr) = !v->tx;
		REG(f, P_COUNT) = v->n;
		REG(f, P_INTR) = 0x11ff;
		f->calls = f->txpos = f->rxpos = 0;
		memset(f->buf, 0xa5, sizeof(f->buf));
		memset(f->tx, 0, sizeof(f->tx));
		req = ep->ops->alloc_request(ep, GFP_KERNEL);
		CHECK(req);
		req->buf = v->tx ? f->rx : f->buf;
		req->length = v->cap;
		req->zero = v->zero;
		req->complete = completed;
		req->context = f;
		ok = !ep->ops->queue(ep, req, GFP_KERNEL) &&
		     ep->ops->queue(ep, req, GFP_KERNEL) == -EINVAL &&
		     pan_service(p) == v->done && f->calls == v->done &&
		     req->actual == v->actual && req->status == v->status &&
		     REG(f, p->csr) == v->csr && REG(f, P_INTR) == v->mask &&
		     !memcmp(f->rx, v->tx ? f->tx : f->buf, v->actual);
		if (v->tx)
			ok &= f->txpos == ALIGN(v->actual, 2);
		else
			ok &= f->rxpos == ALIGN(v->n, 2) &&
			      !memchr_inv(f->buf + v->actual, 0xa5, sizeof(f->buf) - v->actual);
		if (!list_empty(&p->queue)) {
			if (i & 1)
				ok &= !ep->ops->dequeue(ep, req) &&
				      req->status == (v->status == -EINPROGRESS ? -ECONNRESET : v->status);
			else
				ok &= !ep->ops->disable(ep) &&
				      req->status == (v->status == -EINPROGRESS ? -ESHUTDOWN : v->status);
			ok &= f->calls == 1;
		}
		ep->ops->free_request(ep, req);
		CHECK(ok);
	}
	return 0;
}

static int __init control_data_checks(struct fixture *f)
{
	struct pan_ep *p = &f->dev.eps[0];
	struct usb_ep *ep = &p->ep;
	unsigned int i, j;

	for (i = 0; i < ARRAY_SIZE(ep0_data); i++) {
		const struct ep0_case *v = &ep0_data[i];
		struct usb_request *req = ep->ops->alloc_request(ep, GFP_KERNEL);
		bool ok;

		CHECK(req);
		f->calls = f->txpos = f->rxpos = 0;
		memset(f->buf, 0xa5, sizeof(f->buf));
		memset(f->tx, 0, sizeof(f->tx));
		p->in = v->tx;
		req->buf = v->tx ? f->rx : f->buf;
		req->length = v->n;
		req->zero = v->zero;
		req->complete = completed;
		req->context = f;
		ok = !ep->ops->queue(ep, req, GFP_KERNEL);
		for (j = 0; ok && j < v->count; j++) {
			const struct ep0_event *e = &v->event[j];

			REG(f, P_EP0) = e->mask;
			REG(f, P_COUNT) = min(64U, req->length - req->actual);
			ok = pan_service(p) >= 0 && req->actual == e->actual &&
			     req->status == e->status && REG(f, P_EP0) == e->csr &&
			     f->dev.phase == e->phase &&
			     !memcmp(f->rx, v->tx ? f->tx : f->buf, e->actual);
		}
		ok &= f->calls == 1 && list_empty(&p->queue);
		ep->ops->free_request(ep, req);
		CHECK(ok);
	}
	return 0;
}

static int __init pan_lab_init(void)
{
	struct fixture *f;
	int rc;

	if (!vm || !of_machine_is_compatible("arm,vexpress,v2p-ca9"))
		return -ENODEV;
	f = kzalloc(sizeof(*f), GFP_KERNEL);
	if (!f)
		return -ENOMEM;
	rc = endpoint_checks(f);
	if (!rc)
		rc = setup_checks(f);
	if (!rc)
		rc = packet_checks(f);
	if (!rc)
		rc = control_data_checks(f);
	kfree(f);
	if (!rc)
		pr_info("AVH-UDC: %zu ARM cases passed in RAM\n",
			ARRAY_SIZE(resources) + ARRAY_SIZE(layout) + ARRAY_SIZE(frames) +
			ARRAY_SIZE(enables) + ARRAY_SIZE(halts) + ARRAY_SIZE(setups) +
			ARRAY_SIZE(packets) + ARRAY_SIZE(ep0_data));
	return rc;
}

static void __exit pan_lab_exit(void) {}
module_init(pan_lab_init);
module_exit(pan_lab_exit);
MODULE_LICENSE("GPL");
MODULE_DESCRIPTION("AVH 8.11 Panasonic device controller core (VExpress conformance only)");
