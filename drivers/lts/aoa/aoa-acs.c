// SPDX-License-Identifier: GPL-2.0-only
// AVH-Z5190BT 8.11 Android accessory host interface, ARM32.
#include <linux/idr.h>
#include <linux/miscdevice.h>
#include <linux/module.h>
#include <linux/mutex.h>
#include <linux/slab.h>
#include <linux/usb.h>

#define HID_REGISTER   0x40045000
#define HID_DESCRIPTOR 0x40085001
#define HID_UNREGISTER 0x40045002
#define TIMEOUT 2000

struct avh_phone {
	struct usb_device *usb;
	struct miscdevice acs, hid;
	struct kref refs;
	int id;
	struct mutex io, reader;
	wait_queue_head_t wait;
	struct urb *rx;
	unsigned int tx_pipe, used;
	int received;
	bool pending, gone;
};

static DEFINE_IDA(numbers);

static void destroy(struct kref *refs)
{
	struct avh_phone *p = container_of(refs, struct avh_phone, refs);

	if (p->rx) {
		kfree(p->rx->transfer_buffer);
		usb_free_urb(p->rx);
	}
	usb_put_dev(p->usb);
	ida_free(&numbers, p->id);
	kfree(p->acs.name);
	kfree(p->hid.name);
	kfree(p);
}

static int acs_open(struct inode *inode, struct file *file)
{
	struct avh_phone *p = container_of(file->private_data, struct avh_phone, acs);

	kref_get(&p->refs);
	file->private_data = p;
	return stream_open(inode, file);
}

static int hid_open(struct inode *inode, struct file *file)
{
	struct avh_phone *p = container_of(file->private_data, struct avh_phone, hid);

	kref_get(&p->refs);
	file->private_data = p;
	return stream_open(inode, file);
}

static int release(struct inode *inode, struct file *file)
{
	struct avh_phone *p = file->private_data;

	kref_put(&p->refs, destroy);
	return 0;
}

static void complete_rx(struct urb *urb)
{
	struct avh_phone *p = urb->context;

	p->received = urb->status ?: urb->actual_length;
	smp_store_release(&p->pending, false);
	wake_up_interruptible(&p->wait);
}

static ssize_t acs_read(struct file *file, char __user *data, size_t size, loff_t *pos)
{
	struct avh_phone *p = file->private_data;
	int rc;

	if (!size)
		return 0;
	if (mutex_lock_interruptible(&p->reader))
		return -ERESTARTSYS;
	for (;;) {
		if (READ_ONCE(p->gone)) {
			rc = -ENODEV;
			break;
		}
		if (!smp_load_acquire(&p->pending)) {
			if (p->received < 0) {
				rc = p->received;
				p->received = 0;
				break;
			}
			if (p->received > p->used) {
				rc = min_t(size_t, p->received - p->used, size);
				if (copy_to_user(data, p->rx->transfer_buffer + p->used, rc))
					rc = -EFAULT;
				else
					p->used += rc;
				break;
			}
			p->used = 0;
			p->received = 0;
			mutex_lock(&p->io);
			WRITE_ONCE(p->pending, true);
			rc = p->gone ? -ENODEV : usb_submit_urb(p->rx, GFP_KERNEL);
			mutex_unlock(&p->io);
			if (rc) {
				WRITE_ONCE(p->pending, false);
				break;
			}
		}
		if (file->f_flags & O_NONBLOCK) {
			rc = -EAGAIN;
			break;
		}
		rc = wait_event_interruptible(p->wait, !smp_load_acquire(&p->pending));
		if (rc)
			break;
	}
	mutex_unlock(&p->reader);
	return rc;
}

static void complete_tx(struct urb *urb)
{
	complete(urb->context);
}

static ssize_t acs_write(struct file *file, const char __user *data, size_t size, loff_t *pos)
{
	struct avh_phone *p = file->private_data;
	DECLARE_COMPLETION_ONSTACK(done);
	struct urb *tx;
	int rc;
	void *buf;

	if (!size)
		return 0;
	size = min_t(size_t, size, SZ_64K);
	buf = memdup_user(data, size);
	if (IS_ERR(buf))
		return PTR_ERR(buf);
	tx = usb_alloc_urb(0, GFP_KERNEL);
	if (!tx) {
		kfree(buf);
		return -ENOMEM;
	}
	usb_fill_bulk_urb(tx, p->usb, p->tx_pipe, buf, size, complete_tx, &done);
	/* 8.11 aoa_acs_write at image +0x263e00. End even a full-size
	 * packet with a short transfer so a larger receiver buffer completes. */
	tx->transfer_flags |= URB_ZERO_PACKET;
	mutex_lock(&p->io);
	rc = p->gone ? -ENODEV : usb_submit_urb(tx, GFP_KERNEL);
	if (!rc) {
		if (!wait_for_completion_timeout(&done, msecs_to_jiffies(TIMEOUT))) {
			usb_kill_urb(tx);
			rc = -ETIMEDOUT;
		} else {
			rc = tx->status ?: tx->actual_length;
		}
	}
	mutex_unlock(&p->io);
	usb_free_urb(tx);
	kfree(buf);
	return rc;
}

/* Control transfers are serialized with disconnect. The caller supplies only
 * report IDs and bytes. Recipient, request type and routing are fixed. */
static int hid_send(struct avh_phone *p, u8 request, u16 id, u16 index,
		    void *buf, u16 size)
{
	int n;

	if (p->gone)
		return -ENODEV;
	n = usb_control_msg(p->usb, usb_sndctrlpipe(p->usb, 0), request,
			    USB_TYPE_VENDOR | USB_RECIP_DEVICE, id, index, buf, size, TIMEOUT);
	return n == size ? 0 : -EINVAL;
}

static ssize_t hid_write(struct file *file, const char __user *data, size_t size, loff_t *pos)
{
	struct avh_phone *p = file->private_data;
	void *buf;
	u16 id;
	int rc;

	if (size <= sizeof(id))
		return -EIO;
	if (size - sizeof(id) > U16_MAX)
		return -EMSGSIZE;
	if (copy_from_user(&id, data, sizeof(id)))
		return -EFAULT;
	buf = memdup_user(data + sizeof(id), size - sizeof(id));
	if (IS_ERR(buf))
		return PTR_ERR(buf);
	mutex_lock(&p->io);
	rc = hid_send(p, 57, id, 0, buf, size - sizeof(id));
	mutex_unlock(&p->io);
	kfree(buf);
	return rc ? rc : size - sizeof(id);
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
	if (copy_from_user(&hdr, (void __user *)arg, _IOC_SIZE(cmd)))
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

			rc = hid_send(p, 56, hdr.id, offset, buf + offset, size);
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
	.owner = THIS_MODULE, .open = acs_open, .release = release,
	.write = acs_write, .read = acs_read,
};

static const struct file_operations hid_ops = {
	.owner = THIS_MODULE, .open = hid_open, .release = release,
	.write = hid_write, .unlocked_ioctl = hid_ioctl,
};

static void unplug(struct avh_phone *p)
{
	mutex_lock(&p->io);
	WRITE_ONCE(p->gone, true);
	mutex_unlock(&p->io);
	usb_kill_urb(p->rx);
	kref_put(&p->refs, destroy);
}

static int attach(struct usb_interface *intf, const struct usb_device_id *id)
{
	struct usb_endpoint_descriptor *in, *out;
	struct avh_phone *p;
	int rc, size;
	void *buf;

	rc = usb_find_common_endpoints(intf->cur_altsetting, &in, &out, NULL, NULL);
	if (rc)
		return rc;
	size = usb_endpoint_maxp(in);
	if (!size)
		return -EINVAL;
	p = kzalloc(sizeof(*p), GFP_KERNEL);
	if (!p)
		return -ENOMEM;
	p->id = ida_alloc_max(&numbers, 127, GFP_KERNEL);
	if (p->id < 0) {
		rc = p->id;
		kfree(p);
		return rc;
	}
	kref_init(&p->refs);
	mutex_init(&p->io);
	mutex_init(&p->reader);
	init_waitqueue_head(&p->wait);
	p->usb = usb_get_dev(interface_to_usbdev(intf));
	p->tx_pipe = usb_sndbulkpipe(p->usb, out->bEndpointAddress);
	p->acs = (struct miscdevice) {
		.minor = MISC_DYNAMIC_MINOR, .fops = &acs_ops, .parent = &intf->dev,
		.name = kasprintf(GFP_KERNEL, "aoaACS%d", p->id),
	};
	p->hid = (struct miscdevice) {
		.minor = MISC_DYNAMIC_MINOR, .fops = &hid_ops, .parent = &intf->dev,
		.name = kasprintf(GFP_KERNEL, "aoaHID%d", p->id),
	};
	p->rx = usb_alloc_urb(0, GFP_KERNEL);
	rc = -ENOMEM;
	if (!p->acs.name || !p->hid.name || !p->rx)
		goto fail;
	buf = kmalloc(size, GFP_KERNEL);
	if (!buf)
		goto fail;
	usb_fill_bulk_urb(p->rx, p->usb, usb_rcvbulkpipe(p->usb, in->bEndpointAddress),
			  buf, size, complete_rx, p);
	rc = misc_register(&p->acs);
	if (rc)
		goto fail;
	rc = misc_register(&p->hid);
	if (rc) {
		misc_deregister(&p->acs);
		unplug(p);
		return rc;
	}
	usb_set_intfdata(intf, p);
	return 0;
fail:
	kref_put(&p->refs, destroy);
	return rc;
}

static void detach(struct usb_interface *intf)
{
	struct avh_phone *p = usb_get_intfdata(intf);

	usb_set_intfdata(intf, NULL);
	misc_deregister(&p->hid);
	misc_deregister(&p->acs);
	unplug(p);
}

#define ACCESSORY(pid) { USB_DEVICE_AND_INTERFACE_INFO(0x18d1, pid, 0xff, 0xff, 0) }
static const struct usb_device_id phones[] = {
	ACCESSORY(0x2d00), ACCESSORY(0x2d01), ACCESSORY(0x2d04), ACCESSORY(0x2d05), {}
};
MODULE_DEVICE_TABLE(usb, phones);

static struct usb_driver avh_driver = {
	.name = "aoa_accessory", .probe = attach, .disconnect = detach, .id_table = phones,
};
module_usb_driver(avh_driver);
MODULE_DESCRIPTION("Gerda Android accessory bulk and HID device nodes");
MODULE_LICENSE("GPL");
