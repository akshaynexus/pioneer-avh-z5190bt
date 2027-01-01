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
static DECLARE_WAIT_QUEUE_HEAD(slot_wait);
static atomic_t slot_generation = ATOMIC_INIT(0);

struct slot_stall {
	int generation;
	bool blocked;
};

static bool vm;
module_param(vm, bool, 0400);
MODULE_PARM_DESC(vm, "Enable an isolated VExpress loopback peer");

/* Both cursors are below size and each accepted frame is shorter than
 * the FIFO. One subtraction handles wrap without division on Cortex-A9.
 */
static unsigned int advance(unsigned int pos, unsigned int count, unsigned int size)
{
	pos += count;
	return pos >= size ? pos - size : pos;
}

static unsigned int queued(unsigned int head, unsigned int tail, unsigned int size)
{
	return tail >= head ? tail - head : size - head + tail;
}

/* The remote CPU is outside Linux's SMP domain. Keep the cursor
 * barriers even on a uniprocessor build and for unnotified messages.
 */
static unsigned int load_cursor(u16 *cursor)
{
	unsigned int value = READ_ONCE(*cursor);

	mb();
	return value;
}

static void publish_cursor(u16 *cursor, unsigned int value)
{
	mb();
	WRITE_ONCE(*cursor, value);
}

/* Check free space before changing either FIFO. Never leave tail == head
 * when a record is pending, even for a zero-length payload.
 */
static int write_position(struct ring *r, unsigned int cap, unsigned int n)
{
	/* Reuse space only after the peer has finished reading it. */
	unsigned int tail = READ_ONCE(r->tail), head = load_cursor(&r->head);

	if (cap != READ_ONCE(r->capacity) || tail >= cap || head >= cap)
		return -2;
	if (n - 2 >= cap)
		return -1;
	if (n >= cap - queued(head, tail, cap))
		return -4;
	return tail;
}

static void write_record(struct ring *r, unsigned int cap, unsigned int tail,
			 const struct message *msg, unsigned int n)
{
	unsigned int first = min(n, cap - tail);

	memcpy(r->data + tail, msg, first);
	if (first < n)
		memcpy(r->data, (const u8 *)msg + first, n - first);
	publish_cursor(&r->tail, advance(tail, n, cap));
}

static void read_record(struct ring *r, unsigned int cap, unsigned int head,
			struct message *msg, unsigned int n)
{
	unsigned int first = min(n, cap - head);

	memcpy(msg, r->data + head, first);
	if (first < n)
		memcpy((u8 *)msg + first, r->data, n - first);
}

/* The VM peer consumes exactly one complete TX record and returns it through
 * the other CPU's FIFO. A full RX FIFO must leave TX untouched.
 */
static int enqueue(struct message *msg)
{
	unsigned int n = 2 + msg->length;
	int tx = write_position(peer.tx, peer.tx_bytes, n);
	int rx = 0;

	if (tx < 0)
		return tx;
	if (peer.loopback) {
		if (peer.tx->head != tx)
			return -2;
		rx = write_position(peer.rx, peer.rx_bytes, n);
		if (rx < 0)
			return rx;
	}
	write_record(peer.tx, peer.tx_bytes, tx, msg, n);
	if (peer.loopback) {
		read_record(peer.tx, peer.tx_bytes, tx, msg, n);
		/* Release the consumed TX bytes before publishing the reply. */
		publish_cursor(&peer.tx->head, peer.tx->tail);
		write_record(peer.rx, peer.rx_bytes, rx, msg, n);
	}
	return msg->length;
}

static int receive_one(unsigned int wanted, void *buf, unsigned int limit,
		       struct slot_stall *stall)
{
	struct pending *p;
	struct ring *r = peer.rx;
	unsigned int result;

	guard(spinlock_irqsave)(&queue_lock);
	unsigned int cap = READ_ONCE(r->capacity);
	unsigned int head = READ_ONCE(r->head), tail = load_cursor(&r->tail);

	if (cap != peer.rx_bytes || tail >= cap || head >= cap)
		return -2;
	while (head != tail && !list_empty(&available)) {
		unsigned int bytes = queued(head, tail, cap);
		unsigned int length, n;
		u8 channel;

		if (bytes < 2)
			return -2;
		channel = READ_ONCE(r->data[head]);
		length = READ_ONCE(r->data[advance(head, 1, cap)]);
		n = 2 + length;
		if (channel >= CHANNELS || length > MAX_DATA || n > bytes)
			return -2;
		p = list_first_entry(&available, struct pending, link);
		read_record(r, cap, head, &p->msg, n);
		if (p->msg.channel != channel || p->msg.length != length)
			return -2;
		head = advance(head, n, cap);
		publish_cursor(&r->head, head);
		/* For a final matching record the free slot already holds our
		 * validated snapshot. Skip two list moves, but never overtake an
		 * older message or consume past the stock 128-slot limit.
		 */
		if (head == tail && channel == wanted && list_empty(&inbox[wanted]))
			goto deliver;
		list_move_tail(&p->link, &inbox[channel]);
	}
	if (list_empty(&inbox[wanted])) {
		/* A nonempty FIFO here means all 128 slots are occupied.
		 * No further doorbell is needed to consume those bytes.
		 * Snapshot while holding queue_lock to cover a release just
		 * before this reader reaches the wait queue.
		 */
		if (stall && head != tail) {
			stall->generation = atomic_read(&slot_generation);
			stall->blocked = true;
		}
		return -5;
	}
	p = list_first_entry(&inbox[wanted], struct pending, link);
	list_move_tail(&p->link, &available);
	if (unlikely(head != tail)) {
		atomic_inc(&slot_generation);
		wake_up_interruptible(&slot_wait);
	}
deliver:
	result = min_t(unsigned int, limit, p->msg.length);
	if (result)
		memcpy(buf, p->msg.payload, result);
	return result;
}

static bool valid(unsigned int route, unsigned int n)
{
	return (route >> 28) <= ISC_BELLS && (route & 0xfffffff) < CHANNELS &&
	       n <= MAX_DATA;
}

static int transmit(struct message *msg, unsigned int route, unsigned int length)
{
	unsigned long flags;
	int result;

	msg->channel = route & 31;
	msg->length = length;
	spin_lock_irqsave(&queue_lock, flags);
	result = isc_tx_lock(&peer);
	if (!result) {
		result = enqueue(msg);
		isc_tx_finish(&peer, result < 0 ? 0 : route >> 28);
	}
	spin_unlock_irqrestore(&queue_lock, flags);
	return result;
}

/* Kernel callers use ISC results, not Linux errno. Linux is CPU 1 on Gerda.
 * VM peer mirrors each complete transmit record on the same channel.
 */
int isc_send(unsigned int dest, unsigned int route, const void *buf, unsigned int length)
{
	struct message msg;

	if (dest != 0 || !valid(route, length) || (length && !buf))
		return -1;
	if (length)
		memcpy(msg.payload, buf, length);
	return transmit(&msg, route, length);
}
EXPORT_SYMBOL(isc_send);

/* Clients must never connect a hardware buffer to the simulated peer or
 * send controller requests that refer to a test-only RAM window.
 */
bool isc_is_loopback(void)
{
	return peer.loopback;
}
EXPORT_SYMBOL_GPL(isc_is_loopback);

int isc_receive(unsigned int route, void *buf, unsigned int length)
{
	struct isc_notice *notice;

	if (!valid(route, length) || (length && !buf))
		return -1;
	if (!(route >> 28))
		return receive_one(route, buf, length, NULL);

	/* .text+0xd0c selects a queue by the high nibble. Snapshot the IRQ
	 * count before draining so an interrupt between drain and sleep is
	 * visible. As in isc_notify_wait (+0x608), retry after one jiffy for
	 * a missed doorbell or an unnotified message. Local slot releases
	 * can resume a reader immediately without altering the IRQ counts.
	 */
	notice = &peer.notice[(route >> 28) - 1];
	for (;;) {
		struct slot_stall stall = {};
		int count = atomic_read(&notice->count);
		int result = receive_one(route & 31, buf, length, &stall);
		long waited;

		if (result != -5)
			return result;
		if (stall.blocked)
			waited = wait_event_interruptible_timeout(slot_wait,
					atomic_read(&slot_generation) != stall.generation, 1);
		else
			waited = wait_event_interruptible_timeout(notice->wait,
					atomic_read(&notice->count) != count, 1);
		if (waited < 0)
			return -5;
		if (!waited && peer.loopback)
			atomic_inc(&peer.vm_retries);
	}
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
	struct message msg;
	int rc;

	switch (cmd) {
	case ISC_WRITE:
		if (copy_from_user(&tx, arg, sizeof(tx)))
			return -EFAULT;
		if (tx.destination || !valid(tx.route, tx.length))
			return -EINVAL;
		if (tx.length && copy_from_user(msg.payload, u64_to_user_ptr((u64)tx.address),
						tx.length))
			return -EFAULT;
		return user_result(transmit(&msg, tx.route, tx.length));
	case ISC_READ:
		if (copy_from_user(&rx, arg, sizeof(rx)))
			return -EFAULT;
		rc = isc_receive(rx.route, msg.payload, rx.capacity);
		if (rc > 0 && copy_to_user(u64_to_user_ptr((u64)rx.address), msg.payload, rc))
			return -EFAULT;
		return user_result(rc);
	default:
		return isc_memory_ioctl(file, cmd, arg);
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

/* VM-only observation point. No payloads, addresses or hardware controls.
 * The IRQ handler runs synchronously under queue_lock in this mode.
 */
static ssize_t vm_state_show(struct device *dev, struct device_attribute *attr, char *buf)
{
	struct isc_notice *n = peer.notice;

	guard(spinlock_irqsave)(&queue_lock);
	return sysfs_emit(buf, "%u %u %u %u %u %x %x %u %u %u %u %u %u %u\n",
			  peer.tx->head, peer.tx->tail, peer.rx->head, peer.rx->tail,
			  peer.control->lock[0], peer.vm_send, peer.vm_ack,
			  atomic_read(&n[0].count), atomic_read(&n[1].count),
			  atomic_read(&n[2].count), atomic_read(&n[3].count),
			  atomic_read(&n[4].count), atomic_read(&peer.vm_retries),
			  atomic_read(&slot_generation));
}
static DEVICE_ATTR_RO(vm_state);
static struct attribute *isc_vm_attrs[] = {
	&dev_attr_vm_state.attr, NULL,
};
ATTRIBUTE_GROUPS(isc_vm);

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
	rc = isc_memory_init(&peer);
	if (rc)
		goto close_link;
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
	dev = device_create_with_groups(isc_class, NULL, MKDEV(major, 0), NULL,
					peer.loopback ? isc_vm_groups : NULL, "isc");
	if (!IS_ERR(dev)) {
		wmb();
		WRITE_ONCE(peer.rx->state, 3);
		wmb();
		return 0;
	}
	rc = PTR_ERR(dev);
	class_destroy(isc_class);
unregister:
	unregister_chrdev(major, "isc");
close_link:
	isc_memory_exit();
	isc_link_close(&peer);
	return rc;
}

static void __exit isc_exit(void)
{
	device_destroy(isc_class, MKDEV(major, 0));
	class_destroy(isc_class);
	unregister_chrdev(major, "isc");
	isc_memory_exit();
	isc_link_close(&peer);
}
module_init(isc_init);
module_exit(isc_exit);
MODULE_LICENSE("GPL");
MODULE_DESCRIPTION("Gerda ISC ARM32 message transport with optional VExpress peer");
