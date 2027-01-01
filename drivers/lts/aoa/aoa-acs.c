// SPDX-License-Identifier: GPL-2.0-only
// AVH-Z5190BT 8.11 Android accessory host interface, ARM32.
#include <linux/cdev.h>
#include <linux/module.h>
#include <linux/mutex.h>
#include <linux/of.h>
#include <linux/poll.h>
#include <linux/semaphore.h>
#include <linux/slab.h>
#include <linux/usb.h>

#define HID_REGISTER   0x40045000
#define HID_DESCRIPTOR 0x40085001
#define HID_UNREGISTER 0x40045002
#define TIMEOUT 2000
#define ACS_MINOR_BASE 192
#define HID_MINORS 128
#define RX_PACKETS 10
#define TX_LIMIT 16
#define HID_TX_LIMIT 8
enum { HALT_IN, HALT_OUT };

static bool physical;
module_param(physical, bool, 0444);
MODULE_PARM_DESC(physical, "Allow accessory interfaces on Gerda physical hosts");

static bool legacy_poll;
module_param(legacy_poll, bool, 0444);
MODULE_PARM_DESC(legacy_poll, "Report the stock ACS POLLRDNORM bit on an idle writable device");

static bool legacy_hid_index;
module_param(legacy_hid_index, bool, 0444);
MODULE_PARM_DESC(legacy_hid_index, "Use 8.11 HID descriptor packet numbers instead of byte offsets");

struct avh_phone {
	struct usb_device *usb;
	struct device hid;
	struct cdev hid_chr;
	/* Serializes submission with close, suspend, reset and disconnect.
	 * Neither a completion nor a sleeping reader/writer holds io.
	 */
	struct mutex io;
	wait_queue_head_t wait;
	struct urb *rx;
	struct usb_anchor submitted, reports;
	struct semaphore report_slots;
	atomic_t hid_error;
	atomic_t writes, error;
	unsigned long halted;
	unsigned int tx_pipe, received, used, opens;
	bool pending, suspended, gone;
};

static struct usb_driver avh_driver;
static const struct class hid_class = { .name = "aoahid" };
static dev_t hid_base;

static void destroy(struct device *dev)
{
	struct avh_phone *p = container_of(dev, struct avh_phone, hid);

	if (p->rx) {
		kfree(p->rx->transfer_buffer);
		usb_free_urb(p->rx);
	}
	usb_put_dev(p->usb);
	kfree(p);
}

/* Preserve the first asynchronous error until read, write or flush. */
static void save_error(struct avh_phone *p, int status)
{
	if (status && status != -ENOENT && status != -ECONNRESET && status != -ESHUTDOWN)
		atomic_cmpxchg(&p->error, 0, status == -EPIPE ? -EPIPE : -EIO);
}

static void complete_rx(struct urb *urb)
{
	struct avh_phone *p = urb->context;
	int status = urb->status;

	/* A terminating zero-length packet is not EOF. Re-arm even when
	 * userspace waits in poll without issuing another read. usb_kill_urb()
	 * prevents resubmission while a port is being quiesced.
	 */
	if (!status && !urb->actual_length &&
	    !READ_ONCE(p->suspended) && !READ_ONCE(p->gone)) {
		status = usb_submit_urb(urb, GFP_ATOMIC);
		if (!status)
			return;
		if (status == -EPERM && (READ_ONCE(p->suspended) || READ_ONCE(p->gone)))
			status = -ENOENT; /* usb_kill_urb rejected resubmission */
	}
	if (urb->status == -EPIPE)
		set_bit(HALT_IN, &p->halted);
	save_error(p, status);
	p->received = status ? 0 : urb->actual_length;
	/* Publish the transfer buffer and length together to rx_idle(). */
	smp_store_release(&p->pending, false);
	wake_up_interruptible(&p->wait);
}

static bool rx_idle(struct avh_phone *p)
{
	/* Pairs with complete_rx() before accessing received or the buffer. */
	return !smp_load_acquire(&p->pending);
}

static int start_rx(struct avh_phone *p)
{
	int rc;

	lockdep_assert_held(&p->io);
	p->used = p->received = 0;
	WRITE_ONCE(p->pending, true);
	rc = usb_submit_urb(p->rx, GFP_KERNEL);
	if (rc) {
		WRITE_ONCE(p->pending, false);
		/* 0xc026c2e8 preserves ENOMEM. A failed submission is
		 * distinct from a completed bulk transaction that stalled.
		 */
		return rc == -ENOMEM ? rc : -EIO;
	}
	return 0;
}

/* A bulk STALL remains in effect until CLEAR_FEATURE. A reset indication
 * and a failed HID control request also report EPIPE, but neither is a
 * bulk halt. Quiesce only the affected pipe before clearing its toggle.
 * Never sleep on endpoint zero from completion or poll.
 */
static int recover_pipes(struct avh_phone *p)
{
	int rc;

	lockdep_assert_held(&p->io);
	if (test_bit(HALT_IN, &p->halted)) {
		usb_kill_urb(p->rx);
		rc = usb_clear_halt(p->usb, p->rx->pipe);
		if (rc)
			return rc;
		clear_bit(HALT_IN, &p->halted);
	}
	if (test_bit(HALT_OUT, &p->halted)) {
		usb_kill_anchored_urbs(&p->submitted);
		rc = usb_clear_halt(p->usb, p->tx_pipe);
		if (rc)
			return rc;
		clear_bit(HALT_OUT, &p->halted);
	}
	return 0;
}

static int acs_open(struct inode *inode, struct file *file)
{
	struct usb_interface *intf = usb_find_interface(&avh_driver, iminor(inode));
	struct avh_phone *p;
	int rc;

	if (!intf)
		return -ENODEV;
	/* usb_open holds the core's minor_rwsem through this callback. */
	p = usb_get_intfdata(intf);
	mutex_lock(&p->io);
	if (p->gone)
		rc = -ENODEV;
	else if (p->suspended)
		rc = -EHOSTUNREACH;
	else {
		/* Only the first open starts the shared receive stream. */
		rc = 0;
		if (!p->opens) {
			atomic_set(&p->error, 0);
			rc = recover_pipes(p);
			if (!rc)
				rc = start_rx(p);
		}
		if (!rc) {
			p->opens++;
			get_device(&p->hid);
			file->private_data = p;
		}
	}
	mutex_unlock(&p->io);
	return rc ?: stream_open(inode, file);
}

static int hid_open(struct inode *inode, struct file *file)
{
	struct avh_phone *p = container_of(inode->i_cdev, struct avh_phone, hid_chr);

	guard(mutex)(&p->io);
	if (p->gone)
		return -ENODEV;
	if (p->suspended)
		return -EHOSTUNREACH;
	get_device(&p->hid);
	file->private_data = p;
	return stream_open(inode, file);
}

static int release(struct inode *inode, struct file *file)
{
	struct avh_phone *p = file->private_data;

	put_device(&p->hid);
	return 0;
}

static void drain(struct usb_anchor *anchor)
{
	if (!usb_wait_anchor_empty_timeout(anchor, 1000))
		usb_kill_anchored_urbs(anchor);
}

static int acs_flush(struct file *file, fl_owner_t owner)
{
	struct avh_phone *p = file->private_data;
	int rc;

	mutex_lock(&p->io);
	if (!p->gone)
		drain(&p->submitted);
	rc = atomic_xchg(&p->error, 0);
	mutex_unlock(&p->io);
	return rc;
}

static int acs_release(struct inode *inode, struct file *file)
{
	struct avh_phone *p = file->private_data;

	mutex_lock(&p->io);
	if (!--p->opens && !p->gone) {
		usb_kill_anchored_urbs(&p->submitted);
		usb_kill_urb(p->rx);
	}
	mutex_unlock(&p->io);
	return release(inode, file);
}

static __poll_t acs_poll(struct file *file, poll_table *wait)
{
	struct avh_phone *p = file->private_data;
	__poll_t mask = 0;

	poll_wait(file, &p->wait, wait);
	mutex_lock(&p->io);
	if (p->gone) {
		mask = EPOLLERR | EPOLLHUP;
	} else if (!p->suspended) {
		if (rx_idle(p)) {
			if (p->received > p->used)
				mask |= EPOLLIN | EPOLLRDNORM;
			/* Another descriptor may have consumed the error
			 * during flush. Do not leave a polling reader idle.
			 */
			else if (!atomic_read(&p->error) && !test_bit(HALT_IN, &p->halted))
				save_error(p, start_rx(p));
		}
		if (atomic_read(&p->writes) < TX_LIMIT)
			mask |= EPOLLOUT | (legacy_poll ? EPOLLRDNORM : EPOLLWRNORM);
		if (atomic_read(&p->error) || READ_ONCE(p->halted))
			mask |= EPOLLERR;
	}
	mutex_unlock(&p->io);
	return mask;
}

static int check_io(struct avh_phone *p)
{
	int rc, saved;

	lockdep_assert_held(&p->io);
	if (p->gone)
		return -ENODEV;
	if (p->suspended)
		return -EHOSTUNREACH;
	saved = atomic_xchg(&p->error, 0);
	rc = recover_pipes(p);
	if (rc)
		return saved ?: rc;
	if (rx_idle(p) && p->used == p->received) {
		rc = start_rx(p);
		if (saved)
			save_error(p, rc);
	}
	return saved ?: rc;
}

static ssize_t acs_read(struct file *file, char __user *data, size_t size, loff_t *pos)
{
	struct avh_phone *p = file->private_data;
	int rc;

	if (!size)
		return 0;
	for (;;) {
		if (mutex_lock_interruptible(&p->io))
			return -ERESTARTSYS;
		rc = check_io(p);
		if (rc)
			break;
		if (rx_idle(p) && p->received) {
			rc = min_t(size_t, p->received - p->used, size);
			if (copy_to_user(data, p->rx->transfer_buffer + p->used, rc)) {
				rc = -EFAULT;
				break;
			}
			p->used += rc;
			if (p->used == p->received)
				save_error(p, start_rx(p));
			break;
		}
		mutex_unlock(&p->io);
		if (file->f_flags & O_NONBLOCK)
			return -EAGAIN;
		rc = wait_event_interruptible(p->wait, rx_idle(p) ||
				atomic_read(&p->error) || READ_ONCE(p->gone) ||
				READ_ONCE(p->suspended));
		if (rc)
			return rc;
	}
	mutex_unlock(&p->io);
	return rc;
}

static void complete_tx(struct urb *urb)
{
	struct avh_phone *p = urb->context;

	if (urb->status == -EPIPE)
		set_bit(HALT_OUT, &p->halted);
	save_error(p, urb->status);
	atomic_dec(&p->writes);
	wake_up_interruptible(&p->wait);
}

static ssize_t acs_write(struct file *file, const char __user *data, size_t size, loff_t *pos)
{
	struct avh_phone *p = file->private_data;
	struct urb *tx;
	void *buf;
	int rc;

	if (!size)
		return 0;
	for (;;) {
		if (mutex_lock_interruptible(&p->io))
			return -ERESTARTSYS;
		rc = check_io(p);
		if (rc)
			goto out;
		if (atomic_read(&p->writes) < TX_LIMIT)
			break;
		mutex_unlock(&p->io);
		if (file->f_flags & O_NONBLOCK)
			return -EAGAIN;
		rc = wait_event_interruptible(p->wait, atomic_read(&p->writes) < TX_LIMIT ||
				atomic_read(&p->error) || READ_ONCE(p->gone) ||
				READ_ONCE(p->suspended));
		if (rc)
			return rc;
	}

	/* 8.11 queues writes asynchronously. Bound live buffers to 1 MiB per
	 * accessory so a stopped phone cannot exhaust the receiver's memory.
	 */
	size = min_t(size_t, size, SZ_64K);
	buf = memdup_user(data, size);
	if (IS_ERR(buf)) {
		rc = PTR_ERR(buf);
		goto out;
	}
	tx = usb_alloc_urb(0, GFP_KERNEL);
	if (!tx) {
		kfree(buf);
		rc = -ENOMEM;
		goto out;
	}
	usb_fill_bulk_urb(tx, p->usb, p->tx_pipe, buf, size, complete_tx, p);
	tx->transfer_flags |= URB_ZERO_PACKET | URB_FREE_BUFFER;
	usb_anchor_urb(tx, &p->submitted);
	atomic_inc(&p->writes);
	rc = usb_submit_urb(tx, GFP_KERNEL);
	if (rc) {
		atomic_dec(&p->writes);
		usb_unanchor_urb(tx);
	}
	usb_free_urb(tx);
out:
	mutex_unlock(&p->io);
	return rc ? rc : size;
}

/* Control transfers are serialized with disconnect. The caller supplies only
 * report IDs and bytes. Recipient, request type and routing are fixed.
 */
static int hid_send(struct avh_phone *p, u8 request, u16 id, u16 index,
		    void *buf, u16 size)
{
	int n;

	if (p->gone)
		return -ENODEV;
	if (p->suspended)
		return -EHOSTUNREACH;
	n = usb_control_msg(p->usb, usb_sndctrlpipe(p->usb, 0), request,
			    USB_TYPE_VENDOR | USB_RECIP_DEVICE, id, index, buf, size, TIMEOUT);
	return n == size ? 0 : -EINVAL;
}

/* aoa_hid_write at 0xc026c8a0 submits request 57 asynchronously.
 * Each report owns its setup packet until the control URB completes.
 * The USB core frees the report buffer with the last URB reference.
 */
static void complete_hid(struct urb *urb)
{
	struct avh_phone *p = urb->context;

	if (urb->status)
		atomic_set(&p->hid_error, urb->status == -EPIPE ? -EPIPE : -EIO);
	kfree(urb->setup_packet);
	up(&p->report_slots);
}

static int hid_flush(struct file *file, fl_owner_t owner)
{
	struct avh_phone *p = file->private_data;

	mutex_lock(&p->io);
	drain(&p->reports);
	/* Unlike ACS flush, 0xc026c838 clears the saved error unconditionally. */
	atomic_set(&p->hid_error, 0);
	mutex_unlock(&p->io);
	return 0;
}

static int hid_status(struct avh_phone *p)
{
	if (READ_ONCE(p->gone))
		return -ENODEV;
	if (READ_ONCE(p->suspended))
		return -EHOSTUNREACH;
	return atomic_read(&p->hid_error) ? atomic_xchg(&p->hid_error, 0) : 0;
}

static ssize_t hid_write(struct file *file, const char __user *data, size_t size, loff_t *pos)
{
	struct avh_phone *p = file->private_data;
	struct usb_ctrlrequest *setup;
	struct urb *urb;
	void *buf;
	__le16 id;
	int rc;

	if (size <= sizeof(id))
		return -EIO;
	size -= sizeof(id);
	if (size > U16_MAX)
		return -EMSGSIZE;
	if (file->f_flags & O_NONBLOCK) {
		if (down_trylock(&p->report_slots))
			return -EAGAIN;
	} else if (down_interruptible(&p->report_slots)) {
		return -ERESTARTSYS;
	}

	/* 0xc026c900 checks the saved completion error after reserving
	 * a slot, before allocating a URB or accessing the user's report.
	 * Recheck under io before submission in case reset raced the copy.
	 */
	rc = hid_status(p);
	if (rc)
		goto release_slot;
	if (copy_from_user(&id, data, sizeof(id))) {
		rc = -EFAULT;
		goto release_slot;
	}
	buf = memdup_user(data + sizeof(id), size);
	if (IS_ERR(buf)) {
		rc = PTR_ERR(buf);
		goto release_slot;
	}
	urb = usb_alloc_urb(0, GFP_KERNEL);
	setup = kmalloc(sizeof(*setup), GFP_KERNEL);
	if (!urb || !setup) {
		kfree(buf);
		rc = -ENOMEM;
		goto free;
	}
	*setup = (struct usb_ctrlrequest) {
		.bRequestType = USB_TYPE_VENDOR | USB_RECIP_DEVICE,
		.bRequest = 57,
		.wValue = id,
		.wLength = cpu_to_le16(size),
	};
	usb_fill_control_urb(urb, p->usb, usb_sndctrlpipe(p->usb, 0),
			     (u8 *)setup, buf, size, complete_hid, p);
	urb->transfer_flags |= URB_FREE_BUFFER;
	mutex_lock(&p->io);
	rc = hid_status(p);
	if (!rc) {
		usb_anchor_urb(urb, &p->reports);
		rc = usb_submit_urb(urb, GFP_KERNEL);
		if (rc)
			usb_unanchor_urb(urb);
	}
	mutex_unlock(&p->io);
	if (!rc) {
		usb_free_urb(urb);
		return size;
	}
free:
	kfree(setup);
	usb_free_urb(urb);
release_slot:
	up(&p->report_slots);
	return rc;
}

static long hid_ioctl(struct file *file, unsigned int cmd, unsigned long arg)
{
	struct avh_phone *p = file->private_data;
	struct {
		u16 id, len;
		u32 ptr;
	} hdr = {};
	unsigned int offset, step;
	void *buf = NULL;
	int rc;

	if (cmd != HID_REGISTER && cmd != HID_DESCRIPTOR && cmd != HID_UNREGISTER)
		return -EINVAL;
	/* The encoded size is four, but 0xc026cd58 fetches just the ID. */
	if (copy_from_user(&hdr, (void __user *)arg,
			   cmd == HID_UNREGISTER ? sizeof(hdr.id) : _IOC_SIZE(cmd)))
		return -EINVAL;
	if (cmd == HID_DESCRIPTOR) {
		if (!hdr.len)
			return -EINVAL;
		buf = memdup_user(u64_to_user_ptr((u64)hdr.ptr), hdr.len);
		if (IS_ERR(buf))
			return PTR_ERR(buf);
	}
	mutex_lock(&p->io);
	if (cmd == HID_DESCRIPTOR) {
		step = usb_endpoint_maxp(&p->usb->ep0.desc);
		rc = -EINVAL;
		for (offset = 0; step && offset < hdr.len; offset += step) {
			u16 size = min_t(unsigned int, step, hdr.len - offset);

			/* 8.11 indexes chunks by ordinal, while standard AOA
			 * indexes by byte position in the complete descriptor.
			 */
			u16 index = legacy_hid_index ? offset / step : offset;

			rc = hid_send(p, 56, hdr.id, index, buf + offset, size);
			if (rc)
				break;
		}
	} else if (cmd == HID_REGISTER) {
		rc = hid_send(p, 54, hdr.id, hdr.len, NULL, 0);
	} else {
		rc = hid_send(p, 55, hdr.id, 0, NULL, 0);
	}
	mutex_unlock(&p->io);
	kfree(buf);
	return rc;
}

static const struct file_operations acs_ops = {
	.owner = THIS_MODULE, .open = acs_open, .release = acs_release,
	.write = acs_write, .read = acs_read, .poll = acs_poll, .flush = acs_flush,
};

static const struct file_operations hid_ops = {
	.owner = THIS_MODULE, .open = hid_open, .release = release,
	.write = hid_write, .unlocked_ioctl = hid_ioctl, .flush = hid_flush,
};

static struct usb_class_driver acs_class = {
	.name = "aoaACS%d", .fops = &acs_ops, .minor_base = ACS_MINOR_BASE,
};

static void unplug(struct usb_interface *intf, struct avh_phone *p)
{
	/* Publish hangup before the USB minor can be reused. Do not hold io
	 * across usb_deregister_dev(), which waits for concurrent opens.
	 */
	mutex_lock(&p->io);
	WRITE_ONCE(p->gone, true);
	usb_kill_anchored_urbs(&p->reports);
	usb_kill_urb(p->rx);
	usb_kill_anchored_urbs(&p->submitted);
	mutex_unlock(&p->io);
	wake_up_interruptible(&p->wait);
	usb_deregister_dev(intf, &acs_class);
	usb_set_intfdata(intf, NULL);
	put_device(&p->hid);
}

static int attach(struct usb_interface *intf, const struct usb_device_id *id)
{
	struct usb_endpoint_descriptor *in, *out;
	struct avh_phone *p;
	struct usb_device *usb = interface_to_usbdev(intf);
	int rc, size, index;
	void *buf;

	if (of_machine_is_compatible("arm,vexpress,v2p-ca9")) {
		if (strcmp(dev_name(usb->bus->controller), "dummy_hcd.0"))
			return -ENODEV;
	} else if (!physical || !of_machine_is_compatible("panasonic,gerdac-hwe")) {
		return -ENODEV;
	}

	rc = usb_find_common_endpoints(intf->cur_altsetting, &in, &out, NULL, NULL);
	if (rc)
		return rc;
	size = RX_PACKETS * usb_endpoint_maxp(in);
	if (!size)
		return -EINVAL;
	p = kzalloc(sizeof(*p), GFP_KERNEL);
	if (!p)
		return -ENOMEM;
	device_initialize(&p->hid);
	p->hid.release = destroy;
	p->hid.class = &hid_class;
	p->hid.parent = &intf->dev;
	mutex_init(&p->io);
	init_waitqueue_head(&p->wait);
	init_usb_anchor(&p->submitted);
	init_usb_anchor(&p->reports);
	sema_init(&p->report_slots, HID_TX_LIMIT);
	p->usb = usb_get_dev(usb);
	p->tx_pipe = usb_sndbulkpipe(p->usb, out->bEndpointAddress);
	p->rx = usb_alloc_urb(0, GFP_KERNEL);
	rc = -ENOMEM;
	if (!p->rx)
		goto fail;
	buf = kmalloc(size, GFP_KERNEL);
	if (!buf)
		goto fail;
	usb_fill_bulk_urb(p->rx, p->usb, usb_rcvbulkpipe(p->usb, in->bEndpointAddress),
			  buf, size, complete_rx, p);
	usb_set_intfdata(intf, p);
	rc = usb_register_dev(intf, &acs_class);
	if (rc)
		goto fail;
	index = intf->minor - (IS_ENABLED(CONFIG_USB_DYNAMIC_MINORS) ? 0 : ACS_MINOR_BASE);
	if (index >= HID_MINORS) {
		rc = -ENOSPC;
		goto deregister;
	}
	p->hid.devt = hid_base + index;
	rc = dev_set_name(&p->hid, "aoaHID%d", index);
	if (rc)
		goto deregister;
	cdev_init(&p->hid_chr, &hid_ops);
	p->hid_chr.owner = THIS_MODULE;
	rc = cdev_device_add(&p->hid_chr, &p->hid);
	if (!rc)
		return 0;
deregister:
	unplug(intf, p);
	return rc;
fail:
	usb_set_intfdata(intf, NULL);
	put_device(&p->hid);
	return rc;
}

static void detach(struct usb_interface *intf)
{
	struct avh_phone *p = usb_get_intfdata(intf);

	cdev_device_del(&p->hid_chr, &p->hid);
	unplug(intf, p);
}

static int pause_io(struct usb_interface *intf)
{
	struct avh_phone *p = usb_get_intfdata(intf);

	mutex_lock(&p->io);
	WRITE_ONCE(p->suspended, true);
	drain(&p->submitted);
	usb_kill_urb(p->rx);
	drain(&p->reports);
	mutex_unlock(&p->io);
	wake_up_interruptible(&p->wait);
	return 0;
}

static int suspend(struct usb_interface *intf, pm_message_t message)
{
	return pause_io(intf);
}

static int restart_io(struct usb_interface *intf, bool reset)
{
	struct avh_phone *p = usb_get_intfdata(intf);
	int rc = 0;

	mutex_lock(&p->io);
	WRITE_ONCE(p->suspended, false);
	if (reset) {
		/* USB reset already cleared both bulk endpoint halts. */
		p->halted = 0;
		atomic_set(&p->hid_error, -EPIPE);
	}
	if (p->opens) {
		if (reset)
			atomic_set(&p->error, -EPIPE);
		if (!test_bit(HALT_IN, &p->halted) && (reset || p->received == p->used))
			rc = start_rx(p);
		/* 0xc026c36c..0xc026c38c finishes resume even if RX
		 * submission failed. Expose the failure to the open file
		 * and let the next operation rearm the receive transfer.
		 */
		if (rc) {
			atomic_cmpxchg(&p->error, 0, rc);
			dev_warn_ratelimited(&intf->dev, "receive restart failed: %d\n", rc);
		}
	}
	mutex_unlock(&p->io);
	wake_up_interruptible(&p->wait);
	return 0;
}

static int resume(struct usb_interface *intf)
{
	return restart_io(intf, false);
}

static int post_reset(struct usb_interface *intf)
{
	return restart_io(intf, true);
}

#define ACCESSORY(pid) { USB_DEVICE_AND_INTERFACE_INFO(0x18d1, pid, 0xff, 0xff, 0) }
static const struct usb_device_id phones[] = {
	ACCESSORY(0x2d00), ACCESSORY(0x2d01), ACCESSORY(0x2d04), ACCESSORY(0x2d05), {}
};
MODULE_DEVICE_TABLE(usb, phones);

static struct usb_driver avh_driver = {
	.name = "aoa_accessory", .probe = attach, .disconnect = detach, .id_table = phones,
	.suspend = suspend, .resume = resume, .reset_resume = post_reset,
	.pre_reset = pause_io, .post_reset = post_reset,
};

static int __init avh_init(void)
{
	int rc;

	rc = alloc_chrdev_region(&hid_base, 0, HID_MINORS, hid_class.name);
	if (rc)
		return rc;
	rc = class_register(&hid_class);
	if (!rc) {
		/* The isolated dummy bus can exercise the real USB core PM
		 * callbacks on demand. The receiver keeps its system-sleep
		 * policy, so idle time cannot suspend an active projection.
		 */
		avh_driver.supports_autosuspend =
			of_machine_is_compatible("arm,vexpress,v2p-ca9");
		rc = usb_register(&avh_driver);
		if (!rc)
			return 0;
		class_unregister(&hid_class);
	}
	unregister_chrdev_region(hid_base, HID_MINORS);
	return rc;
}

static void __exit avh_exit(void)
{
	usb_deregister(&avh_driver);
	class_unregister(&hid_class);
	unregister_chrdev_region(hid_base, HID_MINORS);
}

module_init(avh_init);
module_exit(avh_exit);
MODULE_DESCRIPTION("Gerda Android accessory bulk and HID device nodes");
MODULE_LICENSE("GPL");
