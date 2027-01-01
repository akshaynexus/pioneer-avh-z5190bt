// SPDX-License-Identifier: GPL-2.0-only
/* AVH 8.11 Panasonic USB device controller. */
#include <linux/unaligned.h>
#include <linux/slab.h>
#include "panasonic.h"

/* Legacy platform data. The final memory range is shared. IRQ numbers
 * describe the vendor kernel, not interrupt-domain specifiers for Linux 6.
 */
#define LEGACY_IRQ(n) { .start = n, .flags = IORESOURCE_IRQ | IORESOURCE_IRQ_HIGHLEVEL }
const struct resource pan_resources[2][6] = {
	{ DEFINE_RES_MEM(0x9c009000, 0x100), DEFINE_RES_MEM(0x9c008000, 0x30),
	  DEFINE_RES_MEM(0x9c005000, 0x300), LEGACY_IRQ(160), LEGACY_IRQ(175), LEGACY_IRQ(176) },
	{ DEFINE_RES_MEM(0x9c039000, 0x100), DEFINE_RES_MEM(0x9c038000, 0x30),
	  DEFINE_RES_MEM(0x9c005000, 0x300), LEGACY_IRQ(165), LEGACY_IRQ(177), LEGACY_IRQ(178) },
};

static u32 rd(struct pan_dev *d, unsigned int reg)
{
	return d->bus.read(d->bus.ctx, reg);
}

static void wr(struct pan_dev *d, unsigned int reg, u32 value)
{
	d->bus.write(d->bus.ctx, reg, value);
}

static struct pan_ep *to_pan(struct usb_ep *ep)
{
	return container_of(ep, struct pan_ep, ep);
}

static int frame(struct usb_gadget *g)
{
	struct pan_dev *d = container_of(g, struct pan_dev, gadget);
	u32 raw = rd(d, P_FRAME);

	/* The overlap of bit 11 is deliberate. See the stock routine at 0x880. */
	return ((raw & 0xfff) << 3) | ((raw >> 11) & 7);
}

static int selfpowered(struct usb_gadget *g, int value)
{
	g->is_selfpowered = value & 1;
	return 0;
}

static int wakeup(struct usb_gadget *g)
{
	return -ENOTSUPP;
}

static const struct usb_gadget_ops gadget_ops = {
	.get_frame = frame,
	.set_selfpowered = selfpowered,
	.wakeup = wakeup,
};

static void reset_ep(struct pan_ep *p)
{
	struct pan_dev *d = p->dev;

	p->active = false;
	p->ep.desc = NULL;
	wr(d, P_INTR, rd(d, P_INTR) & ~BIT(p->id));
	wr(d, P_INDEX, p->id);
	wr(d, P_EP_RESET, 0);
}

static int enable(struct usb_ep *ep, const struct usb_endpoint_descriptor *desc)
{
	struct pan_ep *p = to_pan(ep);
	struct pan_dev *d = p->dev;
	unsigned long flags;
	unsigned int max;
	int rc = 0;

	if (!desc || desc->bDescriptorType != USB_DT_ENDPOINT || !p->id)
		return -EINVAL;
	max = le16_to_cpu(desc->wMaxPacketSize) & 0x1fff;
	spin_lock_irqsave(&d->lock, flags);
	if (p->active)
		rc = -EINVAL;
	else if (!d->driver || !d->gadget.speed)
		rc = -ESHUTDOWN;
	else if (usb_endpoint_xfer_bulk(desc) &&
		 ((d->gadget.speed == USB_SPEED_HIGH && max != 512) ||
		  (d->gadget.speed == USB_SPEED_FULL && max > 64)))
		rc = -ERANGE;
	else if (!max || max > ep->maxpacket_limit)
		rc = -ERANGE;
	else {
		p->active = true;
		ep->desc = desc;
		ep->address = desc->bEndpointAddress;
		ep->maxpacket = max;
		p->in = usb_endpoint_dir_in(desc);
		p->iso = usb_endpoint_xfer_isoc(desc);
		p->halted = p->wedged = false;
		p->csr = p->in ? P_IN : P_OUT;
		wr(d, P_INDEX, p->id);
		wr(d, P_MODE, ((max >> 3) << 4) | (p->iso ? BIT(2) : 0) | !p->in);
		/* Both writes occur on the original controller. */
		wr(d, p->csr, rd(d, p->csr) | BIT(11));
		wr(d, p->csr, rd(d, p->csr) | BIT(11));
	}
	spin_unlock_irqrestore(&d->lock, flags);
	return rc;
}

static int halt_locked(struct pan_ep *p, bool value, bool wedge)
{
	struct pan_dev *d = p->dev;
	u32 csr;
	int rc = 0;

	lockdep_assert_held(&d->lock);
	if (!p->active || p->iso)
		rc = -EINVAL;
	else if (!d->driver || !d->gadget.speed)
		rc = -ESHUTDOWN;
	else {
		wr(d, P_INDEX, p->id);
		csr = rd(d, p->csr);
		if (value && p->in && ((csr & BIT(1)) || !list_empty(&p->queue)))
			return -EAGAIN;
		if (!p->id) {
			wr(d, P_EP0, csr | 0x22);
		} else if (value) {
			wr(d, p->csr, csr | BIT(4) | !p->in);
		} else {
			wr(d, p->csr, (csr & ~BIT(4)) | BIT(6) | !p->in);
			if (!list_empty(&p->queue))
				wr(d, P_INTR, rd(d, P_INTR) | BIT(p->id));
		}
		p->halted = value;
		p->wedged = value && (wedge || p->wedged);
	}
	return rc;
}

static int halt(struct pan_ep *p, bool value, bool wedge)
{
	struct pan_dev *d = p->dev;
	unsigned long flags;
	int rc;

	spin_lock_irqsave(&d->lock, flags);
	rc = halt_locked(p, value, wedge);
	spin_unlock_irqrestore(&d->lock, flags);
	return rc;
}

static int set_halt(struct usb_ep *ep, int value)
{
	return halt(to_pan(ep), value, false);
}

static int set_wedge(struct usb_ep *ep)
{
	return halt(to_pan(ep), true, true);
}

static int fifo_status(struct usb_ep *ep)
{
	struct pan_ep *p = to_pan(ep);
	struct pan_dev *d = p->dev;
	unsigned long flags;
	int available;

	spin_lock_irqsave(&d->lock, flags);
	if (p->in) {
		available = -EOPNOTSUPP;
	} else {
		wr(d, P_INDEX, p->id);
		available = ((rd(d, p->csr) & 1) || d->gadget.speed) ? rd(d, P_COUNT) : 0;
	}
	spin_unlock_irqrestore(&d->lock, flags);
	return available;
}

static void fifo_flush(struct usb_ep *ep)
{
	struct pan_ep *p = to_pan(ep);
	struct pan_dev *d = p->dev;
	unsigned long flags;

	spin_lock_irqsave(&d->lock, flags);
	if (p->active && p->id && d->driver && d->gadget.speed) {
		wr(d, P_INDEX, p->id);
		wr(d, p->csr, (rd(d, p->csr) & ~1U) | BIT(11) | !p->in);
	}
	spin_unlock_irqrestore(&d->lock, flags);
}

/* usb_request.list belongs to the function driver. */
struct pan_req {
	struct usb_request usb;
	struct list_head node;
};

static struct usb_request *alloc_request(struct usb_ep *ep, gfp_t flags)
{
	struct pan_req *req = kzalloc(sizeof(*req), flags);

	if (!req)
		return NULL;
	INIT_LIST_HEAD(&req->node);
	atomic_inc(&to_pan(ep)->dev->allocated_requests);
	return &req->usb;
}

static void free_request(struct usb_ep *ep, struct usb_request *req)
{
	atomic_dec(&to_pan(ep)->dev->allocated_requests);
	kfree(container_of(req, struct pan_req, usb));
}

static int queue(struct usb_ep *ep, struct usb_request *req, gfp_t flags)
{
	struct pan_ep *p = to_pan(ep);
	struct pan_dev *d = p->dev;
	struct pan_req *r = container_of(req, struct pan_req, usb);
	unsigned long irq;
	int rc = 0;

	if (!req || !req->complete || !req->buf || req->num_sgs)
		return -EINVAL;
	spin_lock_irqsave(&d->lock, irq);
	if (!p->active || !list_empty(&r->node) ||
	    (!p->id && (d->phase != PAN_IDLE || !list_empty(&p->queue))))
		rc = -EINVAL;
	else if (!d->driver || !d->gadget.speed)
		rc = -ESHUTDOWN;
	/* A service event represents one ISO interval. The bus must never
	 * split a sample packet across intervals or append a bulk ZLP.
	 */
	else if (p->iso && (req->zero || req->length > ep->maxpacket))
		rc = -EOPNOTSUPP;
	else {
		req->status = -EINPROGRESS;
		req->actual = 0;
		list_add_tail(&r->node, &p->queue);
		if (!p->id)
			d->phase = PAN_KICK;
		else if (!p->halted) {
			wr(d, P_INTR, rd(d, P_INTR) | BIT(p->id));
			if (d->bus.kick && list_is_singular(&p->queue))
				d->bus.kick(d->bus.ctx);
		}
	}
	spin_unlock_irqrestore(&d->lock, irq);
	return rc;
}

static void finish(struct pan_ep *p, struct pan_req *r, int status)
{
	struct pan_dev *d = p->dev;
	u32 index;

	lockdep_assert_held(&d->lock);
	list_del_init(&r->node);
	if (r->usb.status == -EINPROGRESS)
		r->usb.status = status;
	if (p->id && list_empty(&p->queue))
		wr(d, P_INTR, rd(d, P_INTR) & ~BIT(p->id));
	index = rd(d, P_INDEX);
	spin_unlock(&d->lock);
	usb_gadget_giveback_request(&p->ep, &r->usb);
	spin_lock(&d->lock);
	wr(d, P_INDEX, index);
}

static void drain_locked(struct pan_ep *p)
{
	while (!list_empty(&p->queue))
		finish(p, list_first_entry(&p->queue, struct pan_req, node), -ESHUTDOWN);
}

static int dequeue(struct usb_ep *ep, struct usb_request *req)
{
	struct pan_ep *p = to_pan(ep);
	struct pan_req *r;
	unsigned long flags;
	int rc = -EINVAL;

	spin_lock_irqsave(&p->dev->lock, flags);
	list_for_each_entry(r, &p->queue, node) {
		if (&r->usb == req) {
			finish(p, r, -ECONNRESET);
			rc = 0;
			break;
		}
	}
	spin_unlock_irqrestore(&p->dev->lock, flags);
	return rc;
}

#ifdef AVH_PAN_LAB
/* Withdraw one bulk OUT on the RAM controller without dropping the link. */
int pan_lab_cancel_out(struct pan_dev *d, unsigned long id)
{
	struct pan_ep *p;
	unsigned long flags;
	int rc = -ENODEV;

	if (!id || id >= ARRAY_SIZE(d->eps))
		return -EINVAL;
	p = &d->eps[id];
	spin_lock_irqsave(&d->lock, flags);
	if (p->active && !p->in && p->ep.address == id && p->ep.desc &&
	    usb_endpoint_xfer_bulk(p->ep.desc) && !d->suspended) {
		rc = -EAGAIN;
		if (!list_empty(&p->queue)) {
			finish(p, list_first_entry(&p->queue, struct pan_req, node),
			       -ECONNRESET);
			rc = 0;
		}
	}
	spin_unlock_irqrestore(&d->lock, flags);
	return rc;
}
#endif

static int disable(struct usb_ep *ep)
{
	struct pan_ep *p = to_pan(ep);
	unsigned long flags;
	int rc = -EINVAL;

	spin_lock_irqsave(&p->dev->lock, flags);
	if (p->id && p->active) {
		reset_ep(p);
		drain_locked(p);
		rc = 0;
	}
	spin_unlock_irqrestore(&p->dev->lock, flags);
	return rc;
}

static int setup_locked(struct pan_dev *d);

/* Process one ready packet from an acknowledged endpoint interrupt. */
static int service_locked(struct pan_ep *p)
{
	struct pan_dev *d = p->dev;
	struct pan_req *r;
	struct usb_request *req;
	unsigned int remaining, count, i;
	u8 *buf;
	u32 csr;
	int rc = 0;

	lockdep_assert_held(&d->lock);
	wr(d, P_INDEX, p->id);
	if (p->id && p->csr && (rd(d, p->csr) & BIT(5)))
		wr(d, p->csr, rd(d, p->csr) & ~BIT(5));
	if (!p->id) {
		/* The controller generates a separate interrupt for the status
		 * stage of exact multiples of the 64-byte control packet.
		 */
		u32 status = rd(d, P_EP0);

		if (status & BIT(8))
			wr(d, P_EP0, rd(d, P_EP0) & ~BIT(8));
		if (status & BIT(4))
			wr(d, P_EP0, rd(d, P_EP0) & ~BIT(4));
		status = rd(d, P_EP0);
		if (status & (BIT(6) | BIT(9))) {
			bool aborted = status & BIT(6);

			wr(d, P_EP0, aborted ? status & ~0x60 : status | BIT(10));
			d->phase = PAN_IDLE;
			if (!list_empty(&p->queue)) {
				r = list_first_entry(&p->queue, struct pan_req, node);
				finish(p, r, aborted ? -ECONNABORTED : 0);
			}
			goto out;
		}
		if (d->phase == PAN_TX_END && !(status & 5)) {
			wr(d, P_EP0, status | 0x84);
			d->phase = PAN_IDLE;
			goto out;
		}
		if (d->phase == PAN_IDLE && (status & BIT(0)))
			return setup_locked(d);
		if (d->phase == PAN_KICK) {
			wr(d, P_EP0, status | 2);
			d->phase = p->in ? PAN_TX : PAN_RX;
		} else if (d->phase == PAN_IDLE || (p->in && (status & 5))) {
			goto out;
		}
	}
	if (!p->active || p->halted || list_empty(&p->queue))
		goto out;
	r = list_first_entry(&p->queue, struct pan_req, node);
	req = &r->usb;
	remaining = req->length - req->actual;
	buf = req->buf + req->actual;
	wr(d, P_INDEX, p->id);
	csr = rd(d, p->csr);
	if (!p->id && !req->length) {
		wr(d, P_EP0, csr | (p->in ? 0x84 : 0x82));
		d->phase = PAN_IDLE;
		goto out;
	}
	if ((p->id && !!(csr & BIT(0)) == p->in) ||
	    (!p->id && !p->in && !(csr & BIT(0))))
		goto out;
	if (p->in) {
		count = min_t(unsigned int, remaining, p->ep.maxpacket);
		i = round_down(count, 8);
		if (i) {
			int sent = d->bus.push_aligned(d->bus.ctx, p->fifo, buf, i);

			if (sent < 0 || sent > i) {
				rc = sent < 0 ? sent : -EIO;
				finish(p, r, rc);
				goto out;
			}
			if (sent != i)
				count = sent;
		}
		for (; i + 1 < count; i += 2)
			wr(d, p->fifo, get_unaligned_le16(buf + i));
		if (i < count)
			wr(d, p->fifo, buf[i]);
		if (p->id)
			wr(d, p->csr, csr | 1 | ((count & 1) << 2));
	} else {
		count = rd(d, P_COUNT);
		if (count > p->ep.maxpacket_limit) {
			rc = -EOVERFLOW;
			finish(p, r, rc);
			goto out;
		}
		for (i = 0; i < count; i += 2) {
			u16 word = rd(d, p->fifo);

			if (i < remaining)
				buf[i] = word;
			if (i + 1 < count && i + 1 < remaining)
				buf[i + 1] = word >> 8;
		}
		if (p->id)
			wr(d, p->csr, csr & ~1U);
		if (remaining < count)
			req->status = -EOVERFLOW;
	}
	req->actual += min(remaining, count);
	if (!p->id) {
		bool last = count < 64 || req->actual == req->length;

		if (p->in) {
			bool exact = remaining == 64;

			d->phase = exact ? PAN_TX_END : last ? PAN_IDLE : PAN_TX;
			wr(d, P_EP0, csr | 4 | ((count & 1) << 3) |
			   (last && !exact ? BIT(7) : 0));
			if (exact && req->zero)
				last = false;
		} else {
			d->phase = last ? PAN_IDLE : PAN_RX;
			wr(d, P_EP0, csr | (last ? 0x82 : 2));
		}
		if (last) {
			finish(p, r, 0);
			rc = 1;
		}
		goto out;
	}
	if (count < p->ep.maxpacket || (req->actual == req->length && !req->zero)) {
		finish(p, r, 0);
		rc = 1;
	}
out:
	return rc;
}

/* The stock queue path can prime an idle FIFO immediately. A Linux 6
 * giveback must not run on the queue call stack (function locks may be
 * held). The physical backend schedules this pass for newly nonempty EPs.
 */
void pan_service_ready(struct pan_dev *d)
{
	unsigned long flags;
	unsigned int i;
	u32 index;

	spin_lock_irqsave(&d->lock, flags);
	index = rd(d, P_INDEX);
	for (i = 1; i < ARRAY_SIZE(d->eps); i++) {
		struct pan_ep *p = &d->eps[i];

		if (!d->driver || !d->gadget.speed || d->suspended)
			break;
		if (!p->active || p->halted || list_empty(&p->queue))
			continue;
		wr(d, P_INDEX, i);
		if (!!(rd(d, p->csr) & BIT(0)) != p->in)
			service_locked(p);
	}
	wr(d, P_INDEX, index);
	spin_unlock_irqrestore(&d->lock, flags);
}

static const struct usb_ep_ops ep_ops = {
	.enable = enable,
	.disable = disable,
	.alloc_request = alloc_request,
	.free_request = free_request,
	.queue = queue,
	.dequeue = dequeue,
	.set_halt = set_halt,
	.set_wedge = set_wedge,
	.fifo_status = fifo_status,
	.fifo_flush = fifo_flush,
};

/* Handle the idle EP0 SETUP transaction. Delegate class requests outside
 * the controller lock so the function driver can queue the data stage.
 */
static int setup_locked(struct pan_dev *d)
{
	struct usb_ctrlrequest ctrl;
	struct pan_ep *p;
	int i, rc;
	u16 idx, value, length;
	u8 recipient;

	lockdep_assert_held(&d->lock);
	if (!(rd(d, P_EP0) & 1))
		return -EAGAIN;
	if (!d->gadget.speed)
		d->gadget.speed = (rd(d, P_CTRL) & BIT(5)) ? USB_SPEED_HIGH : USB_SPEED_FULL;
	if (rd(d, P_COUNT) != sizeof(ctrl))
		return -EPROTO;
	for (i = 0; i < sizeof(ctrl); i += 2)
		put_unaligned_le16(rd(d, P_FIFO), (u8 *)&ctrl + i);
	/* A protocol STALL from the previous control transfer expires at
	 * SETUP. Keep endpoint feature halts and explicit wedges intact.
	 */
	if (!d->eps[0].wedged)
		d->eps[0].halted = false;
	d->eps[0].in = ctrl.bRequestType & USB_DIR_IN;
	idx = le16_to_cpu(ctrl.wIndex);
	length = le16_to_cpu(ctrl.wLength);
	recipient = ctrl.bRequestType & USB_RECIP_MASK;
	p = (idx & USB_ENDPOINT_NUMBER_MASK) ? NULL : &d->eps[0];
	for (i = 1; !p && i < ARRAY_SIZE(d->eps); i++) {
		struct pan_ep *candidate = &d->eps[i];

		if (candidate->active && !((candidate->ep.address ^ idx) & 0x8f))
			p = candidate;
	}
	if (ctrl.bRequest == USB_REQ_SET_ADDRESS && !ctrl.bRequestType &&
	    le16_to_cpu(ctrl.wValue) <= 127 && !idx && !length) {
		d->address = le16_to_cpu(ctrl.wValue);
		wr(d, P_ADDR, rd(d, P_ADDR) | BIT(7) | d->address);
		wr(d, P_EP0, rd(d, P_EP0) | 0x82);
		if (d->gadget.udc)
			usb_gadget_set_state(&d->gadget, d->address ?
					     USB_STATE_ADDRESS : USB_STATE_DEFAULT);
		return 0;
	}
	if (ctrl.bRequest == USB_REQ_GET_STATUS &&
	    (ctrl.bRequestType & (USB_TYPE_MASK | USB_DIR_IN)) == USB_DIR_IN) {
		switch (recipient) {
		case USB_RECIP_DEVICE:
			value = d->gadget.is_selfpowered | (d->remote_wakeup << 1);
			break;
		case USB_RECIP_INTERFACE:
			value = 0;
			break;
		case USB_RECIP_ENDPOINT:
			if (!p || length > 2)
				goto delegate;
			wr(d, P_INDEX, p->id);
			value = !!(rd(d, p->csr) & (p->id ? BIT(4) : BIT(5)));
			wr(d, P_INDEX, 0);
			break;
		default:
			goto delegate;
		}
		wr(d, P_EP0, rd(d, P_EP0) | 2);
		wr(d, P_FIFO, value);
		wr(d, P_EP0, rd(d, P_EP0) | 0x84);
		return 0;
	}
	if ((ctrl.bRequest == USB_REQ_SET_FEATURE || ctrl.bRequest == USB_REQ_CLEAR_FEATURE) &&
	    ctrl.bRequestType == USB_RECIP_ENDPOINT && p && p->id &&
	    ctrl.wValue == 0 && !length) {
		bool set = ctrl.bRequest == USB_REQ_SET_FEATURE;

		if (set || !p->wedged) {
			rc = halt_locked(p, set, false);
			wr(d, P_INDEX, 0);
			if (rc)
				goto stall;
		}
		wr(d, P_EP0, rd(d, P_EP0) | 0x82);
		return 0;
	}
delegate:
	spin_unlock(&d->lock);
	rc = d->driver && d->driver->setup ? d->driver->setup(&d->gadget, &ctrl) : -EOPNOTSUPP;
	spin_lock(&d->lock);
	if (rc >= 0)
		return rc;
stall:
	wr(d, P_INDEX, 0);
	wr(d, P_EP0, rd(d, P_EP0) | 0xa2);
	return rc;
}

/* panasonic_usb_reinit +0x5f4..0x878. This resets only the controller's
 * internal FIFOs. It neither programs nor starts the external SDMAC.
 * Bound both loops in IRQ context, including a stuck self-clearing bit.
 */
static int reset_dma_fifo(struct pan_dev *d, unsigned int base)
{
	unsigned int i, bytes;

	wr(d, base, PAN_DMA_RESET);
	for (i = 0; i < 1024; i++) {
		if (!(rd(d, base) & PAN_DMA_RESET))
			break;
		cpu_relax();
	}
	if (i == 1024)
		return -ETIMEDOUT;
	bytes = (rd(d, base + PAN_DMA_STATUS) >> 8) & 0xff;
	for (i = 0; i < DIV_ROUND_UP(bytes, 2); i++)
		rd(d, base + PAN_DMA_READ);
	return 0;
}

static int rearm(struct pan_dev *d)
{
	unsigned int i;
	int rc;

	for (i = 1; i < ARRAY_SIZE(d->eps); i++)
		reset_ep(&d->eps[i]);
	rc = reset_dma_fifo(d, P_DMA_FIFO0);
	if (!rc)
		rc = reset_dma_fifo(d, P_DMA_FIFO1);
	if (rc) {
		wr(d, P_INTR, 0);
		return rc;
	}
	for (i = 1; i < ARRAY_SIZE(d->eps); i++) {
		wr(d, P_INDEX, i);
		wr(d, P_MODE, rd(d, P_MODE) & ~BIT(15));
		wr(d, P_START, (i - 1) * 128);
		wr(d, P_SIZE, 128);
	}
	wr(d, P_CTRL, rd(d, P_CTRL) | 1);
	wr(d, P_INTR, PAN_EVENT12 | BIT(0));
	return 0;
}

static void quiesce_locked(struct pan_dev *d)
{
	unsigned int i;

	/* stop_activity at .text+0x369c. Prevent requeue during giveback,
	 * including callbacks on the control endpoint.
	 */
	wr(d, P_INTR, 0);
	d->gadget.speed = USB_SPEED_UNKNOWN;
	d->address = 0;
	d->phase = PAN_IDLE;
	d->suspended = false;
	for (i = 0; i < ARRAY_SIZE(d->eps); i++) {
		struct pan_ep *p = &d->eps[i];

		p->halted = true;
		drain_locked(p);
		p->halted = p->wedged = false;
	}
}

int pan_start(struct usb_gadget *g, struct usb_gadget_driver *driver)
{
	struct pan_dev *d = container_of(g, struct pan_dev, gadget);
	unsigned long flags;
	int rc;

	spin_lock_irqsave(&d->lock, flags);
	rc = rearm(d);
	if (!rc)
		d->driver = driver;
	spin_unlock_irqrestore(&d->lock, flags);
	return rc;
}

int pan_stop(struct usb_gadget *g)
{
	struct pan_dev *d = container_of(g, struct pan_dev, gadget);
	unsigned long flags;

	spin_lock_irqsave(&d->lock, flags);
	d->driver = NULL;
	quiesce_locked(d);
	spin_unlock_irqrestore(&d->lock, flags);
	return 0;
}

static int reset_locked(struct pan_dev *d)
{
	struct usb_gadget_driver *driver = d->gadget.speed ? d->driver : NULL;

	quiesce_locked(d);
	spin_unlock(&d->lock);
	if (driver && d->gadget.udc && driver->reset)
		usb_gadget_udc_reset(&d->gadget, driver);
	else if (driver && driver->disconnect)
		driver->disconnect(&d->gadget);
	spin_lock(&d->lock);
	return rearm(d);
}

static void power_locked(struct pan_dev *d, bool suspend)
{
	struct usb_gadget *g = &d->gadget;
	void (*notify)(struct usb_gadget *);

	if (suspend && !d->suspended)
		d->resume_state = g->state;
	if (g->udc && (suspend || d->suspended))
		usb_gadget_set_state(g, suspend ? USB_STATE_SUSPENDED : d->resume_state);
	d->suspended = suspend;
	if (!suspend && d->bus.kick)
		d->bus.kick(d->bus.ctx);
	if (!g->speed || !d->driver)
		return;
	notify = suspend ? d->driver->suspend : d->driver->resume;
	if (notify) {
		spin_unlock(&d->lock);
		notify(g);
		spin_lock(&d->lock);
	}
}

/* Stock .text+0x45e8 reads both registers once, acknowledges bus events
 * regardless of mask, then walks the original enabled endpoint snapshot.
 * A reset or a completion callback may have changed P_INTR by that point.
 */
irqreturn_t pan_irq(int irq, void *data)
{
	struct pan_dev *d = data;
	unsigned long flags;
	unsigned int i;
	u32 pending, status;

	spin_lock_irqsave(&d->lock, flags);
	status = rd(d, P_STATUS);
	pending = rd(d, P_INTR) & status & PAN_EP_IRQS;
	d->last_error = 0;
	if (status & PAN_RESET) {
		wr(d, P_STATUS, PAN_RESET);
		d->last_error = reset_locked(d);
		if (d->last_error)
			goto out;
	}
	if (status & PAN_RESUME) {
		wr(d, P_STATUS, PAN_RESUME);
		power_locked(d, false);
	}
	if (status & PAN_SUSPEND) {
		wr(d, P_STATUS, PAN_SUSPEND);
		power_locked(d, true);
	}
	if (status & PAN_EVENT12)
		wr(d, P_STATUS, PAN_EVENT12);
	for (i = 0; i < ARRAY_SIZE(d->eps); i++) {
		int rc;

		if (!(pending & BIT(i)))
			continue;
		wr(d, P_STATUS, BIT(i));
		rc = service_locked(&d->eps[i]);
		/* The original panasonic_queue calls ep0_kick at +0x41ec.
		 * Start a delegated request in this same SETUP interrupt,
		 * after the Linux 6 function's queue call has returned.
		 */
		if (!i && rc >= 0 && d->phase == PAN_KICK)
			rc = service_locked(&d->eps[0]);
		if (rc < 0 && !d->last_error)
			d->last_error = rc;
	}
out:
	spin_unlock_irqrestore(&d->lock, flags);
	return IRQ_HANDLED;
}

/* Called only on fresh storage, after the backend handles any PHY and
 * DMA reset. The EP list contains exactly eight data endpoints.
 */
int pan_init(struct pan_dev *d, struct pan_bus bus, struct usb_gadget_driver *driver)
{
	static const char * const names[] = {
		"ep0", "ep1", "ep2", "ep3", "ep4", "ep5", "ep6", "ep7", "ep8"
	};
	unsigned int i;

	spin_lock_init(&d->lock);
	atomic_set(&d->allocated_requests, 0);
	d->bus = bus;
	d->driver = driver;
	d->gadget.ops = &gadget_ops;
	d->gadget.ep0 = &d->eps[0].ep;
	d->gadget.max_speed = USB_SPEED_HIGH;
	INIT_LIST_HEAD(&d->gadget.ep_list);
	for (i = 0; i < ARRAY_SIZE(d->eps); i++) {
		struct pan_ep *p = &d->eps[i];

		p->id = i;
		p->dev = d;
		p->fifo = P_FIFO + 4 * i;
		p->ep.name = names[i];
		p->ep.ops = &ep_ops;
		p->dma_candidate = i == 4; /* Original use_dma=1, dma_ep=0x10 */
		INIT_LIST_HEAD(&p->queue);
		usb_ep_set_maxpacket_limit(&p->ep, i ? 1024 : 64);
		p->ep.caps.dir_in = p->ep.caps.dir_out = 1;
		if (!i) {
			p->ep.caps.type_control = 1;
			p->active = true;
			p->csr = P_EP0;
			continue;
		}
		p->ep.caps.type_bulk = p->ep.caps.type_int = 1;
		p->ep.caps.type_iso = 1;
		list_add_tail(&p->ep.ep_list, &d->gadget.ep_list);
	}
	return rearm(d);
}
