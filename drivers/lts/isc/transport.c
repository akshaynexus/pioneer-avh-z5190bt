// SPDX-License-Identifier: GPL-2.0-only
// Pioneer Gerda ISC, 32-bit message interface. The VM supplies the second CPU.
#include <linux/device.h>
#include <linux/module.h>
#include <linux/of.h>
#include <linux/uaccess.h>
#include <linux/wait.h>
#include "isc.h"
#include "peer.h"

#define CHANNELS 32
#define MAX_DATA 128
#define MAX_QUEUED 128

/* The low 28 bits select the channel. Bits 28..31 select notification 0..5.
 * A FIFO record is two bytes of header followed by exactly length bytes.
 */
struct message {
	u8 channel, length;
	u8 payload[MAX_DATA];
};

struct pending {
	struct list_head link;
	struct message msg;
};

static_assert(offsetof(struct ring, data) == 12);
static_assert(sizeof(struct isc_tx) == 16);
static_assert(sizeof(struct isc_rx) == 12);
static_assert(sizeof(struct isc_memory) == 16);

static struct isc_link peer;
static struct pending pool[MAX_QUEUED];
static LIST_HEAD(available);
static struct list_head inbox[CHANNELS];
static DEFINE_SPINLOCK(queue_lock);
DECLARE_WAIT_QUEUE_HEAD(receivers);
static bool vm;
module_param(vm, bool, 0400);
MODULE_PARM_DESC(vm, "Enable an isolated VExpress loopback peer");

/* Copy a frame in at most two spans. Publish the pointer only after the
 * payload. Never overwrite unread bytes or alias a full and empty FIFO. */
static unsigned int advance(unsigned int pos, unsigned int count, unsigned int size)
{
	return (pos + count) % size;
}

static int enqueue(struct ring *r, const struct message *msg)
{
	unsigned int n = 2 + msg->length;
	unsigned int cap = READ_ONCE(r->capacity);
	unsigned int tail = r->tail, head = smp_load_acquire(&r->head);
	unsigned int first;

	if (cap != peer.tx_bytes || tail >= cap || head >= cap)
		return -2;
	if (msg->length >= cap)
		return -1;
	if (n >= cap - ((tail + cap - head) % cap))
		return -4;
	first = min(n, cap - tail);
	memcpy(r->data + tail, msg, first);
	memcpy(r->data, (const u8 *)msg + first, n - first);
	smp_store_release(&r->tail, advance(tail, n, cap));
	return msg->length;
}

static int drain(struct ring *r)
{
	unsigned int cap = READ_ONCE(r->capacity);
	unsigned int head = r->head, tail = smp_load_acquire(&r->tail);

	if (cap != peer.rx_bytes || tail >= cap || head >= cap)
		return -2;
	while (head != tail && !list_empty(&available)) {
		unsigned int bytes = (tail + cap - head) % cap;
		struct pending *p;
		unsigned int length, n, first;
		u8 channel;

		if (bytes < 2)
			return -2;
		channel = r->data[head];
		length = r->data[advance(head, 1, cap)];
		n = 2 + length;
		if (channel >= CHANNELS || length > MAX_DATA || n > bytes)
			return -2;
		p = list_first_entry(&available, struct pending, link);
		first = min(n, cap - head);
		memcpy(&p->msg, r->data + head, first);
		memcpy((u8 *)&p->msg + first, r->data, n - first);
		if (p->msg.channel != channel || p->msg.length != length)
			return -2;
		list_move_tail(&p->link, &inbox[channel]);
		head = advance(head, n, cap);
		smp_store_release(&r->head, head);
	}
	return 0;
}

static bool valid(unsigned int route, const void *buf, unsigned int n)
{
	return (route >> 28) <= 5 && (route & 0xfffffff) < CHANNELS &&
	       n <= MAX_DATA && (!n || buf);
}

/* Kernel callers use ISC results, not Linux errno. Linux is CPU 1 on Gerda.
 * VM peer mirrors each complete transmit record on the same channel.
 */
int isc_send(unsigned int dest, unsigned int route, const void *buf, unsigned int length)
{
	struct message msg;
	unsigned long flags;
	int result;

	if (dest != 0 || !valid(route, buf, length))
		return -1;
	msg.channel = route & 31;
	msg.length = length;
	if (length)
		memcpy(msg.payload, buf, length);
	spin_lock_irqsave(&queue_lock, flags);
	result = isc_tx_lock(&peer);
	if (!result) {
		result = enqueue(peer.tx, &msg);
		isc_tx_finish(&peer, result < 0 ? 0 : route >> 28);
	}
	spin_unlock_irqrestore(&queue_lock, flags);
	if (result >= 0 && peer.loopback)
		wake_up_interruptible(&receivers);
	return result;
}
EXPORT_SYMBOL(isc_send);

static int receive_one(unsigned int channel, void *buf, unsigned int length)
{
	struct pending *p;
	unsigned long flags;
	int result;

	spin_lock_irqsave(&queue_lock, flags);
	result = drain(peer.rx);
	if (result < 0)
		goto out;
	result = -5;
	if (list_empty(&inbox[channel]))
		goto out;
	p = list_first_entry(&inbox[channel], struct pending, link);
	result = min_t(unsigned int, length, p->msg.length);
	if (result)
		memcpy(buf, p->msg.payload, result);
	list_move_tail(&p->link, &available);
out:
	spin_unlock_irqrestore(&queue_lock, flags);
	/* A waiter may have found the message pool full before this dequeue.
	 * Its channel can now be drained without another interrupt. */
	if (result >= 0 && READ_ONCE(peer.rx->head) != READ_ONCE(peer.rx->tail))
		wake_up_interruptible(&receivers);
	return result;
}

int isc_receive(unsigned int route, void *buf, unsigned int length)
{
	int result;

	if (!valid(route, buf, length))
		return -1;
	if (!(route >> 28))
		return receive_one(route, buf, length);

	/* Wait on notification routes without polling. The condition consumes a
	 * record only on success. Waking before the first wait cannot lose data. */
	if (wait_event_interruptible(receivers,
			(result = receive_one(route & 31, buf, length)) != -5))
		return -5;
	return result;
}
EXPORT_SYMBOL(isc_receive);

static long user_result(int rc)
{
	static const int errors[] = { 0, -EINVAL, -ENODEV, -EBUSY, -ENOMEM, -ENODATA };

	return rc >= 0 ? rc : (rc >= -5 ? errors[-rc] : -ENXIO);
}

static long isc_ioctl(struct file *file, unsigned int cmd, unsigned long addr)
{
	void __user *arg = (void __user *)addr;
	struct isc_tx tx;
	struct isc_rx rx;
	u8 payload[MAX_DATA];
	int rc;

	switch (cmd) {
	case ISC_WRITE:
		if (copy_from_user(&tx, arg, sizeof(tx)))
			return -EFAULT;
		if (tx.length > sizeof(payload))
			return -EINVAL;
		if (tx.length && copy_from_user(payload, u64_to_user_ptr((u64)tx.address), tx.length))
			return -EFAULT;
		return user_result(isc_send(tx.destination, tx.route, payload, tx.length));
	case ISC_READ:
		if (copy_from_user(&rx, arg, sizeof(rx)))
			return -EFAULT;
		rc = isc_receive(rx.route, payload, rx.capacity);
		if (rc > 0 && copy_to_user(u64_to_user_ptr((u64)rx.address), payload, rc))
			return -EFAULT;
		return user_result(rc);
	default:
		return peer.loopback ? isc_memory_ioctl(file, cmd, arg) : -ENODEV;
	}
}

static const struct file_operations isc_ops = {
	.owner = THIS_MODULE,
	.unlocked_ioctl = isc_ioctl,
	.mmap = isc_map,
	.release = isc_close,
};

static int major;
static struct class *isc_class;

static int __init isc_init(void)
{
	struct device *dev;
	int i, rc;

	for (i = 0; i < CHANNELS; i++)
		INIT_LIST_HEAD(&inbox[i]);
	for (i = 0; i < MAX_QUEUED; i++)
		list_add_tail(&pool[i].link, &available);

	rc = isc_link_open(&peer, vm);
	if (rc)
		return rc;
	/* The virtual peer routes outgoing packets back to their channel. */
	if (peer.loopback) {
		peer.rx = peer.tx;
		peer.rx_bytes = peer.tx_bytes;
	}
	major = register_chrdev(0, "isc", &isc_ops);
	if (major < 0) {
		rc = major;
		goto close_link;
	}
	isc_class = class_create("isc");
	if (IS_ERR(isc_class)) {
		rc = PTR_ERR(isc_class);
		goto unregister;
	}
	dev = device_create(isc_class, NULL, MKDEV(major, 0), NULL, "isc");
	if (!IS_ERR(dev)) {
		WRITE_ONCE(peer.rx->state, 3);
		return 0;
	}
	rc = PTR_ERR(dev);
	class_destroy(isc_class);
unregister:
	unregister_chrdev(major, "isc");
close_link:
	isc_link_close(&peer);
	return rc;
}

static void __exit isc_exit(void)
{
	device_destroy(isc_class, MKDEV(major, 0));
	class_destroy(isc_class);
	unregister_chrdev(major, "isc");
	isc_link_close(&peer);
	isc_memory_exit();
}
module_init(isc_init);
module_exit(isc_exit);
MODULE_LICENSE("GPL");
MODULE_DESCRIPTION("Gerda ISC ARM32 message transport with optional VExpress peer");
