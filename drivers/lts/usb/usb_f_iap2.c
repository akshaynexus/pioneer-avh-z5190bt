// SPDX-License-Identifier: GPL-2.0-only
/*
 * Gerda USB packet transport for Linux 6.18 configfs. The stock iAP
 * application owns the protocol. This function only moves opaque packets.
 */
#include <linux/cdev.h>
#include <linux/module.h>
#include <linux/poll.h>
#include <linux/slab.h>
#include <linux/usb/composite.h>
#include <linux/usb/func_utils.h>
#include "avh_iap2.h"

#define IAP_PACKET 512

/* One port per bind. A descriptor retained across unbind must never start
 * reading the next phone's traffic when a new configuration is bound.
 */
struct iap_port {
	struct device node;
	struct cdev chr;
	struct usb_ep *in, *out;
	struct usb_request *tx, *rx;
	wait_queue_head_t wait;
	spinlock_t lock;
	u8 intf;
	bool legacy_profile;
	bool opened, connected, offline, readable, writable, failed;
};

struct iap_function {
	struct usb_function func;
	struct iap_port *port;
};

static struct iap_port *get_port(struct usb_function *f)
{
	return container_of(f, struct iap_function, func)->port;
}

static void release_port(struct device *node)
{
	kfree(container_of(node, struct iap_port, node));
}

static int iap_open(struct inode *inode, struct file *file)
{
	struct iap_port *p = container_of(inode->i_cdev, struct iap_port, chr);
	unsigned long flags;
	int ret = -EBUSY;

	spin_lock_irqsave(&p->lock, flags);
	if (!p->opened) {
		p->opened = true;
		get_device(&p->node);
		file->private_data = p;
		ret = 0;
	}
	spin_unlock_irqrestore(&p->lock, flags);
	return ret ?: stream_open(inode, file);
}

static int iap_release(struct inode *inode, struct file *file)
{
	struct iap_port *p = file->private_data;
	unsigned long flags;

	spin_lock_irqsave(&p->lock, flags);
	p->opened = false;
	spin_unlock_irqrestore(&p->lock, flags);
	put_device(&p->node);
	return 0;
}

static __poll_t iap_events(struct iap_port *p)
{
	unsigned long flags;
	__poll_t mask = 0;

	spin_lock_irqsave(&p->lock, flags);
	if (p->offline)
		mask = EPOLLHUP;
	else if (p->failed)
		mask = EPOLLERR;
	else {
		if (p->readable)
			mask |= EPOLLIN | EPOLLRDNORM;
		if (p->writable)
			mask |= EPOLLOUT | EPOLLWRNORM;
	}
	spin_unlock_irqrestore(&p->lock, flags);
	return mask;
}

static __poll_t iap_poll(struct file *file, poll_table *wait)
{
	struct iap_port *p = file->private_data;
	__poll_t mask;

	poll_wait(file, &p->wait, wait);
	mask = iap_events(p);
	if (!p->legacy_profile || (mask & (EPOLLHUP | EPOLLERR)))
		return mask;
	/* 8.11 iap2_poll +0x54..0x70 labels events by USB direction:
	 * a queued host OUT packet sets 0x104 and room for gadget IN
	 * sets 0x041. Blocking read/write still wait on their own state.
	 */
	return (mask & EPOLLIN ? EPOLLOUT | EPOLLWRNORM : 0) |
	       (mask & EPOLLOUT ? EPOLLIN | EPOLLRDNORM : 0);
}

static void completed(struct usb_ep *ep, struct usb_request *req)
{
	struct iap_port *p = req->context;
	unsigned long flags;

	spin_lock_irqsave(&p->lock, flags);
	if (p->connected) {
		/* 8.11 iap2_in_complete +0x2b0 always returns the IN slot.
		 * A host cancellation must not strand the legacy packet stream.
		 */
		if (ep == p->in && (!req->status || p->legacy_profile))
			p->writable = true;
		/* 8.11 iap2_out_complete +0x874 queues a cancelled OUT too.
		 * Deliver its valid prefix once, then rearm it on read.
		 */
		else if (ep == p->out && p->legacy_profile &&
			 req->status == -ECONNRESET && req->actual <= req->length)
			p->readable = true;
		else if (req->status)
			p->failed = true;
		else
			p->readable = true;
	}
	spin_unlock_irqrestore(&p->lock, flags);
	wake_up_interruptible(&p->wait);
}

/* Consume one packet per call as on the 8.11 driver. Never sleep on a user
 * pointer under the spinlock, never touch requests after disconnect.
 */
static ssize_t transfer(struct file *file, char __user *dst, const char __user *src,
			size_t size, bool tx)
{
	struct iap_port *p = file->private_data;
	struct usb_request *req;
	__poll_t want = tx ? EPOLLOUT : EPOLLIN;
	unsigned long flags;
	u8 packet[IAP_PACKET];
	int rc;

	size = min_t(size_t, size, IAP_PACKET);
	if (tx && copy_from_user(packet, src, size))
		return -EFAULT;

	for (;;) {
		spin_lock_irqsave(&p->lock, flags);
		if (p->offline || p->failed) {
			rc = p->offline ? -ENODEV : -EIO;
			spin_unlock_irqrestore(&p->lock, flags);
			return rc;
		}
		if (tx ? p->writable : p->readable)
			break;
		spin_unlock_irqrestore(&p->lock, flags);
		if (file->f_flags & O_NONBLOCK)
			return -EAGAIN;
		rc = wait_event_interruptible(p->wait,
				iap_events(p) & (want | EPOLLHUP | EPOLLERR));
		if (rc)
			return rc;
	}
	if (tx) {
		req = p->tx;
		p->writable = false;
		memcpy(req->buf, packet, size);
		req->length = size;
	} else {
		req = p->rx;
		p->readable = false;
		size = min_t(size_t, size, req->actual);
		memcpy(packet, req->buf, size);
	}
	rc = usb_ep_queue(tx ? p->in : p->out, req, GFP_ATOMIC);
	if (rc) {
		/* iap2_write +0x5c4 restores readiness after a failed submit. */
		if (tx)
			p->writable = true;
		else
			p->failed = true;
	}
	spin_unlock_irqrestore(&p->lock, flags);
	if (rc) {
		wake_up_interruptible(&p->wait);
		return -EIO;
	}
	if (!tx && copy_to_user(dst, packet, size))
		return -EFAULT;
	return size;
}

static ssize_t iap_read(struct file *f, char __user *buf, size_t size, loff_t *off)
{
	return transfer(f, buf, NULL, size, false);
}

static ssize_t iap_write(struct file *f, const char __user *buf, size_t size, loff_t *off)
{
	return transfer(f, NULL, buf, size, true);
}

static const struct file_operations iap_fops = {
	.owner = THIS_MODULE,
	.open = iap_open,
	.release = iap_release,
	.poll = iap_poll,
	.read = iap_read,
	.write = iap_write,
};

static void iap_disable(struct usb_function *f)
{
	struct iap_port *p = get_port(f);
	unsigned long flags;
	bool enabled;

	spin_lock_irqsave(&p->lock, flags);
	enabled = p->connected;
	p->connected = p->writable = p->readable = false;
	p->offline = true;
	spin_unlock_irqrestore(&p->lock, flags);
	if (enabled) {
		usb_ep_disable(p->out);
		usb_ep_disable(p->in);
	}
	wake_up_interruptible(&p->wait);
}

static int iap_set_alt(struct usb_function *f, unsigned int intf, unsigned int alt)
{
	struct iap_port *p = get_port(f);
	struct usb_gadget *gadget = f->config->cdev->gadget;
	unsigned long flags;
	int rc;

	if (intf != p->intf || alt)
		return -EINVAL;
	if (p->connected)
		iap_disable(f);

	rc = config_ep_by_speed(gadget, f, p->in);
	if (rc)
		return rc;
	rc = config_ep_by_speed(gadget, f, p->out);
	if (rc)
		return rc;
	rc = usb_ep_enable(p->in);
	if (rc)
		return rc;
	rc = usb_ep_enable(p->out);
	if (rc) {
		usb_ep_disable(p->in);
		return rc;
	}

	spin_lock_irqsave(&p->lock, flags);
	p->connected = true;
	p->failed = false;
	rc = usb_ep_queue(p->out, p->rx, GFP_ATOMIC);
	p->writable = !rc;
	p->offline = !!rc;
	spin_unlock_irqrestore(&p->lock, flags);
	if (rc)
		iap_disable(f);
	wake_up_interruptible(&p->wait);
	return rc;
}

/* alloc_ep_req() reads ep->desc, which is only assigned at set_alt. */
static struct usb_request *iap_alloc_req(struct usb_ep *ep)
{
	struct usb_request *req = usb_ep_alloc_request(ep, GFP_KERNEL);

	if (!req)
		return NULL;
	req->buf = kmalloc(IAP_PACKET, GFP_KERNEL);
	if (!req->buf) {
		usb_ep_free_request(ep, req);
		return NULL;
	}
	req->length = IAP_PACKET;
	return req;
}

static void free_requests(struct iap_port *p)
{
	if (p->rx)
		free_ep_req(p->out, p->rx);
	if (p->tx)
		free_ep_req(p->in, p->tx);
}

static void iap_unbind(struct usb_configuration *c, struct usb_function *f)
{
	struct iap_port *p = get_port(f);

	cdev_device_del(&p->chr, &p->node);
	unregister_chrdev_region(p->node.devt, 1);
	iap_disable(f);
	free_requests(p);
	usb_free_all_descriptors(f);
	put_device(&p->node);
	container_of(f, struct iap_function, func)->port = NULL;
}

static int iap_bind(struct usb_configuration *c, struct usb_function *f)
{
	struct usb_string names[] = { { .s = "iAP Interface" }, {} };
	struct usb_gadget_strings lang = { .language = 0x409, .strings = names };
	struct usb_gadget_strings *strings[] = { &lang, NULL };
	struct usb_interface_assoc_descriptor iad = {
		.bLength = sizeof(iad), .bDescriptorType = USB_DT_INTERFACE_ASSOCIATION,
		.bInterfaceCount = 1, .bFunctionClass = USB_CLASS_VENDOR_SPEC,
		.bFunctionSubClass = 0xf0,
	};
	struct usb_interface_descriptor iface = {
		.bLength = USB_DT_INTERFACE_SIZE, .bDescriptorType = USB_DT_INTERFACE,
		.bNumEndpoints = 2, .bInterfaceClass = USB_CLASS_VENDOR_SPEC,
		.bInterfaceSubClass = 0xf0,
	};
	struct usb_endpoint_descriptor in = {
		.bLength = USB_DT_ENDPOINT_SIZE, .bDescriptorType = USB_DT_ENDPOINT,
		.bEndpointAddress = USB_DIR_IN, .bmAttributes = USB_ENDPOINT_XFER_BULK,
	};
	struct usb_endpoint_descriptor out = in, hi_in, hi_out;
	struct usb_descriptor_header *fs[] = {
		(void *)&iad, (void *)&iface, (void *)&in, (void *)&out, NULL,
	};
	struct usb_descriptor_header *hs[] = {
		(void *)&iad, (void *)&iface, (void *)&hi_in, (void *)&hi_out, NULL,
	};
	struct usb_string *s;
	struct iap_port *p;
	int rc;

	/* Legacy iap2_bind +0x904 reserves both the name and an empty ID.
	 * Subsequent NCM/audio strings depend on this numbering.
	 */
	s = usb_gstrings_attach(c->cdev, strings,
				iap2_opts(f->fi)->legacy_profile ? ARRAY_SIZE(names) : 1);
	if (IS_ERR(s))
		return PTR_ERR(s);
	iface.iInterface = s->id;
	rc = usb_interface_id(c, f);
	if (rc < 0)
		return rc;
	iad.bFirstInterface = iface.bInterfaceNumber = rc;

	p = kzalloc(sizeof(*p), GFP_KERNEL);
	if (!p)
		return -ENOMEM;
	p->intf = iface.bInterfaceNumber;
	p->legacy_profile = iap2_opts(f->fi)->legacy_profile;
	device_initialize(&p->node);
	p->node.release = release_port;
	spin_lock_init(&p->lock);
	init_waitqueue_head(&p->wait);
	rc = -ENODEV;
	out.bEndpointAddress = USB_DIR_OUT;
	p->in = usb_ep_autoconfig(c->cdev->gadget, &in);
	p->out = usb_ep_autoconfig(c->cdev->gadget, &out);
	if (!p->in || !p->out)
		goto fail;

	hi_in = in;
	hi_out = out;
	hi_in.wMaxPacketSize = hi_out.wMaxPacketSize = cpu_to_le16(IAP_PACKET);
	rc = usb_assign_descriptors(f, fs, hs, NULL, NULL);
	if (rc)
		goto fail;
	rc = -ENOMEM;
	p->rx = iap_alloc_req(p->out);
	p->tx = iap_alloc_req(p->in);
	if (!p->rx || !p->tx)
		goto free;
	p->rx->context = p->tx->context = p;
	p->rx->complete = p->tx->complete = completed;
	rc = dev_set_name(&p->node, "iap2");
	if (rc)
		goto free;
	/* funcmng also resolves this exact name via /proc/devices. */
	rc = alloc_chrdev_region(&p->node.devt, 0, 1, "USB iap2 gadget");
	if (rc)
		goto free;
	cdev_init(&p->chr, &iap_fops);
	p->chr.owner = THIS_MODULE;
	rc = cdev_device_add(&p->chr, &p->node);
	if (rc) {
		unsigned long flags;

		spin_lock_irqsave(&p->lock, flags);
		p->offline = true;
		spin_unlock_irqrestore(&p->lock, flags);
		wake_up_interruptible(&p->wait);
		unregister_chrdev_region(p->node.devt, 1);
		goto free;
	}
	container_of(f, struct iap_function, func)->port = p;
	return 0;

free:
	free_requests(p);
	usb_free_all_descriptors(f);
fail:
	put_device(&p->node);
	return rc;
}

static void iap_free(struct usb_function *f)
{
	kfree(container_of(f, struct iap_function, func));
}

static struct usb_function *iap_alloc(struct usb_function_instance *fi)
{
	struct iap_function *iap = kzalloc(sizeof(*iap), GFP_KERNEL);

	if (!iap)
		return ERR_PTR(-ENOMEM);
	iap->func.name = "iap2";
	iap->func.bind = iap_bind;
	iap->func.unbind = iap_unbind;
	iap->func.disable = iap_disable;
	iap->func.set_alt = iap_set_alt;
	iap->func.free_func = iap_free;
	return &iap->func;
}

static void iap_release_item(struct config_item *item)
{
	usb_put_function_instance(container_of(to_config_group(item),
						 struct usb_function_instance, group));
}

static struct configfs_item_operations iap_item_ops = {
	.release = iap_release_item,
};

static const struct config_item_type iap_type = {
	.ct_owner = THIS_MODULE,
	.ct_item_ops = &iap_item_ops,
};

static void iap_free_inst(struct usb_function_instance *fi)
{
	kfree(iap2_opts(fi));
}

static struct usb_function_instance *iap_alloc_inst(void)
{
	struct avh_iap2_opts *opts = kzalloc(sizeof(*opts), GFP_KERNEL);
	struct usb_function_instance *fi;

	if (!opts)
		return ERR_PTR(-ENOMEM);
	fi = &opts->instance;
	fi->free_func_inst = iap_free_inst;
	config_group_init_type_name(&fi->group, "", &iap_type);
	return fi;
}

DECLARE_USB_FUNCTION_INIT(iap2, iap_alloc_inst, iap_alloc);
MODULE_DESCRIPTION("AVH Gerda iAP bulk transport");
MODULE_LICENSE("GPL");
