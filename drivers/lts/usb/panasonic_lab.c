// SPDX-License-Identifier: GPL-2.0-only
/* Run the actual 6.18 gadget operations against 8.11 ARM outputs in RAM. */
#include <linux/miscdevice.h>
#include <linux/irq.h>
#include <linux/module.h>
#include <linux/mutex.h>
#include <linux/of.h>
#include <linux/slab.h>
#include <linux/unaligned.h>
#include "panasonic.h"

struct layout_case { u32 ep, size, start, fifo, dma; };
struct resource_case { u32 start, end, flags; };
struct frame_case { u32 raw, expected; };
struct enable_case { int speed, addr, type, max, rc, mode, in, out; };
struct halt_case { int addr, type, status, avail, rc, stalled, flags, clear, resumed, flushed; };
struct setup_case { int high, state, setup[4], speed, csr, reg, address, fifo, in, out, delegated; };
struct packet_case { int speed, type, max, tx, n, cap, zero, done, actual, status, csr, mask; };
struct ep0_event { int mask, actual, csr, phase, status; };
struct ep0_case { int tx, n, zero, count; struct ep0_event event[4]; };
struct irq_case {
	u16 status, mask;
	u8 speed, addr;
	u16 csr;
	u8 trace[16], new_speed, new_address;
	u16 new_mask, new_csr;
	int actual, result;
};
struct reset_case {
	u8 pending[2], delay[2], polls[2], drained[2];
};
#include "udc_vectors.h"

struct fixture {
	struct pan_dev dev;
	struct usb_gadget_ops ops;
	struct mutex host_lock;
	bool attached, cancel_in;
	u32 regs[64];
	u32 size[9], start[9];
	struct usb_endpoint_descriptor desc[9];
	u8 rx[1028], tx[1028], buf[1028];
	unsigned int rxpos, txpos, calls;
	unsigned int irq, ntrace, windows;
	u8 trace[16];
	unsigned int polls[2], drained[2], stuck;
	u8 delay[2];
	bool delegated;
};

#define CHECK(expr) do { \
	if (!(expr)) { \
		pr_err("AVH-UDC %s vector %u line %d: %s\n", __func__, i, __LINE__, #expr); \
		return -EINVAL; \
	} \
} while (0)

#define REG(f, reg) ((f)->regs[(reg) / 4])

/* No board IRQ number or interrupt domain is used. Allocate a fresh
 * software descriptor and dispatch synchronously through Linux's IRQ core.
 */
static int request_soft_irq(struct fixture *f)
{
	int irq = irq_alloc_desc(NUMA_NO_NODE);
	int rc;

	if (irq < 0)
		return irq;
	irq_set_chip_and_handler(irq, &dummy_irq_chip, handle_simple_irq);
	irq_clear_status_flags(irq, IRQ_NOREQUEST);
	rc = request_irq(irq, pan_irq, IRQF_NO_THREAD, "avh-pan-ram", &f->dev);
	if (rc) {
		irq_free_desc(irq);
		return rc;
	}
	f->irq = irq;
	return 0;
}

static void free_soft_irq(struct fixture *f)
{
	free_irq(f->irq, &f->dev);
	irq_free_desc(f->irq);
}

static int interrupt(struct fixture *f, u32 pending)
{
	int rc;

	f->ntrace = 0;
	memset(f->trace, 0, sizeof(f->trace));
	REG(f, P_STATUS) = pending;
	rc = generic_handle_irq_safe(f->irq);
	return rc ? rc : f->dev.last_error;
}

/* 1..16 encode the acknowledged interrupt bit plus one. 17..20 are
 * callbacks in the same order as the ARM instruction trace.
 */
static void record(struct fixture *f, u8 event)
{
	if (f->ntrace < sizeof(f->trace))
		f->trace[f->ntrace] = event;
	f->ntrace++;
}

static u32 bus_read(void *ctx, unsigned int reg)
{
	struct fixture *f = ctx;

	if (reg == P_DMA_FIFO0 || reg == P_DMA_FIFO1) {
		unsigned int i = reg == P_DMA_FIFO1;

		if (++f->polls[i] > f->delay[i] && reg != f->stuck)
			REG(f, reg) &= ~PAN_DMA_RESET;
	}
	if (reg == P_DMA_FIFO0 + PAN_DMA_READ || reg == P_DMA_FIFO1 + PAN_DMA_READ)
		f->drained[reg == P_DMA_FIFO1 + PAN_DMA_READ]++;
	if (reg >= P_FIFO && f->rxpos + 2 <= sizeof(f->rx)) {
		REG(f, reg) = get_unaligned_le16(f->rx + f->rxpos);
		f->rxpos += 2;
	}
	return REG(f, reg);
}

static void bus_write(void *ctx, unsigned int reg, u32 value)
{
	struct fixture *f = ctx;

	if (reg == P_STATUS) {
		record(f, is_power_of_2(value) ? ffs(value) : 0xff);
		REG(f, P_STATUS) &= ~value;
		return;
	}
	if ((reg == P_DMA_FIFO0 || reg == P_DMA_FIFO1) && value == PAN_DMA_RESET) {
		unsigned int i = reg == P_DMA_FIFO1;

		f->polls[i] = f->drained[i] = 0;
	}
	/* The host has no OUT data ready during acknowledgement of SETUP.
	 * Direct packet vectors provide their own register values instead.
	 */
	if (f->attached && reg == P_EP0 && f->dev.phase == PAN_KICK && (value & BIT(1)))
		value &= ~BIT(0);
	REG(f, reg) = value;
	if (reg == P_SIZE) {
		f->windows++;
		f->size[REG(f, P_INDEX)] = value;
	}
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

	if (bytes % 8 || fifo < P_FIFO || fifo > P_FIFO + 32 || fifo % 4 ||
	    bytes > sizeof(f->tx) - f->txpos)
		return -EINVAL;
	if (f->cancel_in && fifo != P_FIFO) {
		f->cancel_in = false;
		return -ECONNRESET;
	}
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

static struct fixture *to_fixture(struct usb_gadget *g)
{
	return container_of(g, struct fixture, dev.gadget);
}

static void resumed(struct usb_gadget *g)
{
	record(to_fixture(g), 17);
}

static void suspended(struct usb_gadget *g)
{
	record(to_fixture(g), 18);
}

static void disconnected(struct usb_gadget *g)
{
	record(to_fixture(g), 19);
}

static struct usb_gadget_driver test_driver = {
	.setup = decline,
	.resume = resumed,
	.suspend = suspended,
	.disconnect = disconnected,
};

static void completed(struct usb_ep *ep, struct usb_request *req)
{
	struct fixture *f = req->context;

	record(f, 20);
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
	CHECK(!pan_init(d, (struct pan_bus){f, bus_read, bus_write, aligned, NULL}, &test_driver));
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
		CHECK(interrupt(f, BIT(0)) == (v->delegated ? -EOPNOTSUPP : 0));
		CHECK(f->ntrace == 1 && f->trace[0] == 1 && !REG(f, P_STATUS));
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

		CHECK(!configure(f, v->speed, v->tx ? 0x82 : 1, v->type, v->max));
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
		     !interrupt(f, BIT(p->id)) && f->calls == v->done &&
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
			ok = !interrupt(f, BIT(0)) && req->actual == e->actual &&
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

static int __init irq_checks(struct fixture *f)
{
	static const u8 payload[] = { 0x6b, 0x00, 0x91, 0x5a, 0xff };
	struct pan_dev *d = &f->dev;
	unsigned int i, j;

	for (i = 0; i < ARRAY_SIZE(irq_cases); i++) {
		const struct irq_case *v = &irq_cases[i];
		struct pan_ep *p = &d->eps[v->addr & 15];
		struct usb_ep *ep = &p->ep;
		struct usb_request *req = NULL;
		u16 remaining = v->status;
		bool ok;

		d->gadget.speed = v->speed;
		d->address = 42;
		d->suspended = false;
		REG(f, P_EP0) = 0;
		REG(f, P_COUNT) = sizeof(payload);
		f->calls = f->txpos = f->rxpos = f->windows = 0;
		if (p->id) {
			CHECK(!configure(f, v->speed, v->addr, USB_ENDPOINT_XFER_BULK, 512));
			memcpy(f->rx, payload, sizeof(payload));
			memset(f->buf, 0xa5, sizeof(payload));
			req = ep->ops->alloc_request(ep, GFP_KERNEL);
			CHECK(req);
			req->buf = p->in ? f->rx : f->buf;
			req->length = sizeof(payload);
			req->complete = completed;
			req->context = f;
			if (ep->ops->queue(ep, req, GFP_KERNEL)) {
				ep->ops->free_request(ep, req);
				return -EINVAL;
			}
		}
		REG(f, p->csr) = v->csr;
		REG(f, P_INTR) = v->mask;
		for (j = 0; j < sizeof(v->trace) && v->trace[j]; j++) {
			if (v->trace[j] <= 16)
				remaining &= ~BIT(v->trace[j] - 1);
		}
		ok = !interrupt(f, v->status) && f->ntrace == j &&
		     !memcmp(f->trace, v->trace, sizeof(v->trace)) &&
		     REG(f, P_STATUS) == remaining && REG(f, P_INTR) == v->new_mask &&
		     REG(f, p->csr) == v->new_csr && d->gadget.speed == v->new_speed &&
		     d->address == v->new_address && d->phase == PAN_IDLE &&
		     f->windows == ((v->status & PAN_RESET) ? 8 : 0);
		if (req) {
			ok &= req->actual == v->actual && req->status == v->result &&
			      f->calls == (v->result != -EINPROGRESS) &&
			      !memcmp(payload, p->in ? f->tx : f->buf, v->actual) &&
			      (p->in ? f->txpos : f->rxpos) == ALIGN(v->actual, 2);
			if (!list_empty(&p->queue))
				ok &= !ep->ops->dequeue(ep, req);
			ep->ops->free_request(ep, req);
		}
		CHECK(ok);
	}
	CHECK(!atomic_read(&d->allocated_requests));
	return 0;
}

static int __init reset_checks(struct fixture *f)
{
	unsigned int i, j;

	for (i = 0; i < ARRAY_SIZE(reset_cases); i++) {
		const struct reset_case *v = &reset_cases[i];

		REG(f, P_DMA_FIFO0 + PAN_DMA_STATUS) = v->pending[0] << 8;
		REG(f, P_DMA_FIFO1 + PAN_DMA_STATUS) = v->pending[1] << 8;
		memcpy(f->delay, v->delay, sizeof(f->delay));
		CHECK(!interrupt(f, PAN_RESET));
		CHECK(REG(f, P_INTR) == 0x1001);
		for (j = 0; j < 2; j++) {
			CHECK(f->polls[j] == v->polls[j]);
			CHECK(f->drained[j] == v->drained[j]);
		}
	}
	/* These fault injections have no terminating legacy equivalent. */
	for (i = 0; i < 2; i++) {
		f->stuck = i ? P_DMA_FIFO1 : P_DMA_FIFO0;
		f->windows = 0;
		CHECK(interrupt(f, PAN_RESET) == -ETIMEDOUT);
		CHECK(!REG(f, P_INTR) && !f->windows);
		f->stuck = 0;
		CHECK(!interrupt(f, PAN_RESET));
		CHECK(REG(f, P_INTR) == 0x1001 && f->windows == 8);
	}
	return 0;
}

/* One open file represents the synthetic host. Only while open does the
 * RAM controller exist on the gadget bus. No physical resources.
 */
struct host_packet {
	u8 endpoint, speed;
	u16 length;
	struct usb_ctrlrequest setup;
	u8 data[512];
};
#define PAN_HOST_PACKET _IOWR('P', 1, struct host_packet)
#define PAN_HOST_RESET _IO('P', 2)
#define PAN_HOST_SUSPEND _IO('P', 3)
#define PAN_HOST_RESUME _IO('P', 4)
#define PAN_HOST_CANCEL_IN _IO('P', 5)
#define PAN_HOST_CANCEL_OUT _IO('P', 6)
static_assert(sizeof(struct host_packet) == 524);
static atomic_t host_busy = ATOMIC_INIT(0);
static int requests_left;
module_param(requests_left, int, 0444);
MODULE_PARM_DESC(requests_left, "Allocated requests after host close, -1 while registered");

static int pullup(struct usb_gadget *g, int on)
{
	struct fixture *f = to_fixture(g);

	mutex_lock(&f->host_lock);
	f->attached = !!on;
	/* The gadget core calls disconnect after pullup(0). Keep the
	 * negotiated speed until then so that u_audio can recycle queued
	 * requests during dequeue, then release them on endpoint disable.
	 */
	if (on)
		g->speed = USB_SPEED_UNKNOWN;
	mutex_unlock(&f->host_lock);
	return 0;
}

static int control(struct fixture *f, struct host_packet *pkt)
{
	struct pan_ep *ep = &f->dev.eps[0];
	unsigned int len = pkt->length;
	unsigned int packets = DIV_ROUND_UP(len, 64) + 1;
	int rc;

	if (le16_to_cpu(pkt->setup.wLength) != len)
		return -EINVAL;
	REG(f, P_CTRL) = pkt->speed == USB_SPEED_HIGH ? BIT(5) : 0;
	REG(f, P_EP0) = 1;
	REG(f, P_COUNT) = sizeof(pkt->setup);
	memcpy(f->rx, &pkt->setup, sizeof(pkt->setup));
	rc = interrupt(f, BIT(0));
	if (REG(f, P_EP0) & BIT(5))
		return -EPIPE;
	if (rc < 0)
		return rc;

	/* The SETUP interrupt must already have kicked a queued request.
	 * Supply any remaining data packets, then the status completion.
	 */
	if (f->dev.phase == PAN_KICK)
		return -EPROTO;
	f->rxpos = 0;
	if (!ep->in)
		memcpy(f->rx, pkt->data, len);
	while (f->dev.phase != PAN_IDLE) {
		if (!packets--) {
			REG(f, P_EP0) = BIT(6);
			interrupt(f, BIT(0));
			return -EPROTO;
		}
		REG(f, P_EP0) = ep->in ? 0 : 1;
		REG(f, P_COUNT) = min(64U, len - min(len, f->rxpos));
		rc = interrupt(f, BIT(0));
		/* A function may also stall in its OUT completion handler. */
		if (REG(f, P_EP0) & BIT(5))
			return -EPIPE;
		if (rc < 0)
			return rc;
	}
	/* The FIFO writes 16 bits. The CSR marks an odd final byte. */
	if (ep->in && f->txpos && (REG(f, P_EP0) & BIT(3)))
		f->txpos--;
	REG(f, P_EP0) = BIT(9);
	rc = interrupt(f, BIT(0));
	if (rc < 0)
		return rc;
	return ep->in ? min(len, f->txpos) : len;
}

static int data_packet(struct fixture *f, struct host_packet *pkt)
{
	unsigned int id = pkt->endpoint & USB_ENDPOINT_NUMBER_MASK;
	struct pan_ep *ep;
	unsigned long flags;
	bool pending;
	int rc;

	if (!id || id >= ARRAY_SIZE(f->dev.eps))
		return -EINVAL;
	ep = &f->dev.eps[id];
	if (!ep->active || ep->ep.address != pkt->endpoint)
		return -ENODEV;
	if (ep->halted)
		return -EPIPE;
	if (pkt->length > ep->ep.maxpacket)
		return -EMSGSIZE;
	spin_lock_irqsave(&f->dev.lock, flags);
	pending = REG(f, P_INTR) & BIT(id);
	spin_unlock_irqrestore(&f->dev.lock, flags);
	if (!pending || !(PAN_EP_IRQS & BIT(id)))
		return -EAGAIN;
	REG(f, ep->csr) = !ep->in;
	REG(f, P_COUNT) = pkt->length;
	if (!ep->in)
		memcpy(f->rx, pkt->data, pkt->length);
	rc = interrupt(f, BIT(id));
	if (rc < 0)
		return rc;
	if (ep->in && f->txpos && (REG(f, ep->csr) & BIT(2)))
		f->txpos--;
	if (ep->in && f->txpos > pkt->length)
		return -EOVERFLOW;
	return ep->in ? f->txpos : pkt->length;
}

static long host_ioctl(struct file *file, unsigned int cmd, unsigned long arg)
{
	struct fixture *f = file->private_data;
	struct host_packet pkt;
	enum usb_device_speed speed;
	bool in;
	int rc;

	if (cmd == PAN_HOST_CANCEL_OUT) {
		mutex_lock(&f->host_lock);
		rc = f->attached ? pan_lab_cancel_out(&f->dev, arg) : -ENODEV;
		mutex_unlock(&f->host_lock);
		return rc;
	}
	if (cmd == PAN_HOST_CANCEL_IN) {
		mutex_lock(&f->host_lock);
		f->cancel_in = true;
		mutex_unlock(&f->host_lock);
		return 0;
	}
	if (cmd == PAN_HOST_RESET || cmd == PAN_HOST_SUSPEND || cmd == PAN_HOST_RESUME) {
		u32 status = cmd == PAN_HOST_RESET ? PAN_RESET :
			     cmd == PAN_HOST_SUSPEND ? PAN_SUSPEND : PAN_RESUME;

		mutex_lock(&f->host_lock);
		rc = f->attached ? interrupt(f, status) : -ENODEV;
		mutex_unlock(&f->host_lock);
		return rc;
	}
	if (cmd != PAN_HOST_PACKET)
		return -ENOTTY;
	if (copy_from_user(&pkt, (void __user *)arg, sizeof(pkt)))
		return -EFAULT;
	if (pkt.length > sizeof(pkt.data) ||
	    (pkt.speed != USB_SPEED_FULL && pkt.speed != USB_SPEED_HIGH))
		return -EINVAL;
	in = (pkt.endpoint ? pkt.endpoint : pkt.setup.bRequestType) & USB_DIR_IN;
	mutex_lock(&f->host_lock);
	speed = f->dev.gadget.speed;
	if (!f->attached || (speed && pkt.speed != speed)) {
		rc = -ENODEV;
		goto out;
	}
	if (f->dev.suspended) {
		rc = -EAGAIN;
		goto out;
	}
	f->rxpos = f->txpos = 0;
	rc = pkt.endpoint ? data_packet(f, &pkt) : control(f, &pkt);
	if (rc > 0 && in)
		memcpy(pkt.data, f->tx, rc);
out:
	mutex_unlock(&f->host_lock);
	if (rc > 0 && in && copy_to_user((void __user *)arg, &pkt, sizeof(pkt)))
		return -EFAULT;
	return rc;
}

static void release_gadget(struct device *dev)
{
	struct fixture *f = to_fixture(dev_to_usb_gadget(dev));

	requests_left = atomic_read(&f->dev.allocated_requests);
	kfree(f);
	atomic_set(&host_busy, 0);
	module_put(THIS_MODULE);
}

static int host_open(struct inode *inode, struct file *file)
{
	struct miscdevice *host = file->private_data;
	struct fixture *f;
	int rc;

	if (atomic_xchg(&host_busy, 1))
		return -EBUSY;
	f = kzalloc(sizeof(*f), GFP_KERNEL);
	if (!f) {
		atomic_set(&host_busy, 0);
		return -ENOMEM;
	}
	mutex_init(&f->host_lock);
	rc = pan_init(&f->dev, (struct pan_bus){f, bus_read, bus_write, aligned, NULL}, NULL);
	if (rc) {
		kfree(f);
		atomic_set(&host_busy, 0);
		return rc;
	}
	f->ops = *f->dev.gadget.ops;
	f->ops.udc_start = pan_start;
	f->ops.udc_stop = pan_stop;
	f->ops.pullup = pullup;
	f->dev.gadget.ops = &f->ops;
	f->dev.gadget.name = host->name;
	requests_left = -1;
	/* ALSA may keep a device reference past close. */
	__module_get(THIS_MODULE);
	rc = usb_add_gadget_udc_release(host->this_device, &f->dev.gadget, release_gadget);
	if (rc)
		return rc;
	rc = request_soft_irq(f);
	if (rc) {
		usb_del_gadget_udc(&f->dev.gadget);
		return rc;
	}
	file->private_data = f;
	return 0;
}

static int host_close(struct inode *inode, struct file *file)
{
	struct fixture *f = file->private_data;

	free_soft_irq(f);
	usb_del_gadget_udc(&f->dev.gadget);
	return 0;
}

static const struct file_operations host_ops = {
	.owner = THIS_MODULE,
	.open = host_open,
	.release = host_close,
	.unlocked_ioctl = host_ioctl,
};

static struct miscdevice host = {
	.minor = MISC_DYNAMIC_MINOR,
	.name = "avh-pan-host",
	.fops = &host_ops,
};

int __init pan_lab_init(void)
{
	struct fixture *f;
	int rc;

	if (!of_machine_is_compatible("arm,vexpress,v2p-ca9"))
		return -ENODEV;
	f = kzalloc(sizeof(*f), GFP_KERNEL);
	if (!f)
		return -ENOMEM;
	rc = endpoint_checks(f);
	if (!rc)
		rc = request_soft_irq(f);
	if (!rc)
		rc = setup_checks(f);
	if (!rc)
		rc = packet_checks(f);
	if (!rc)
		rc = control_data_checks(f);
	if (!rc)
		rc = irq_checks(f);
	if (!rc)
		rc = reset_checks(f);
	if (f->irq)
		free_soft_irq(f);
	kfree(f);
	if (rc)
		return rc;
	pr_info("AVH-UDC: %zu ARM cases passed in RAM\n",
		ARRAY_SIZE(resources) + ARRAY_SIZE(layout) + ARRAY_SIZE(frames) +
		ARRAY_SIZE(enables) + ARRAY_SIZE(halts) + ARRAY_SIZE(setups) +
		ARRAY_SIZE(packets) + ARRAY_SIZE(ep0_data) + ARRAY_SIZE(irq_cases) +
		ARRAY_SIZE(reset_cases));
	return misc_register(&host);
}

void __exit pan_lab_exit(void)
{
	misc_deregister(&host);
}
