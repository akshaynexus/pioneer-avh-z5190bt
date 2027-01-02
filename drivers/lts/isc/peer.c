// SPDX-License-Identifier: GPL-2.0-only
// Gerda-C ISC control page and doorbells. Resolve Linux IRQs through OF.
#include <asm/cputype.h>
#include <linux/ioport.h>
#include <linux/irq.h>
#include <linux/irqdesc.h>
#include <linux/module.h>
#include <linux/of_address.h>
#include <linux/of_irq.h>
#include <linux/sizes.h>
#include <linux/slab.h>
#include "peer.h"
#include "gerda-memory.h"

#define CONTROL_BASE 0x00104000
#define BELL_BASE    0x60400000
#define VM_CONTROL   0x6a400000
#define VM_BELL      0x48004000
#define BELL_SEND    0x11c
#define BELL_ACK     0x19c

static const u32 bell[] = { BIT(11), BIT(12), BIT(29), BIT(30), BIT(31) };
static_assert(ARRAY_SIZE(bell) == ISC_BELLS);
static_assert(sizeof(struct isc_control) == 16);
static_assert(offsetof(struct isc_control, lock) == 8);
static_assert(offsetof(struct ring, data) == 12);

static irqreturn_t notify(int irq, void *data)
{
	struct isc_link *l = data;
	int i;

	for (i = 0; i < ARRAY_SIZE(bell); i++) {
		struct isc_notice *n = &l->notice[i];

		if (n->irq != irq)
			continue;
		if (l->notify)
			writel(bell[i], l->notify + BELL_ACK);
		if (l->loopback)
			l->vm_ack = l->notify ? readl(l->notify + BELL_ACK) : bell[i];
		/* .text+0x4c acknowledges before waking one of five queues. */
		atomic_inc(&n->count);
		wake_up_interruptible(&n->wait);
		return IRQ_HANDLED;
	}
	return IRQ_NONE;
}

static int bind_rings(struct isc_link *l)
{
	struct isc_control *c = l->control;
	unsigned int start[2], end[2];
	struct ring *ring[2];
	int i;

	if (READ_ONCE(c->signature) != 0x1062 || READ_ONCE(c->count) != 2)
		return -ENODEV;
	for (i = 0; i < 2; i++) {
		unsigned int cap;

		start[i] = READ_ONCE(c->offset[i]);
		if (start[i] < sizeof(*c) || start[i] > SZ_16K - sizeof(struct ring) ||
		    !IS_ALIGNED(start[i], 4))
			return -EINVAL;
		ring[i] = (struct ring *)((u8 *)c + start[i]);
		cap = READ_ONCE(ring[i]->capacity);
		end[i] = start[i] + sizeof(struct ring) + cap;
		if (cap < 3 || end[i] > SZ_16K || READ_ONCE(ring[i]->head) >= cap ||
		    READ_ONCE(ring[i]->tail) >= cap)
			return -EINVAL;
	}
	if (start[0] < end[1] && start[1] < end[0])
		return -EINVAL;
	l->tx = ring[0];
	l->rx = ring[1];
	l->tx_bytes = end[0] - start[0] - sizeof(struct ring);
	l->rx_bytes = end[1] - start[1] - sizeof(struct ring);
	return 0;
}

/* Only the test board owns both ends. A physical peer must have populated
 * its own FIFOs before the Linux driver can bind. */
static int map_link(struct isc_link *l, struct device_node *np)
{
	struct resource res;
	u32 base = l->loopback ? VM_CONTROL : CONTROL_BASE;
	u32 bells = l->loopback ? VM_BELL : BELL_BASE;
	int rc;

	if (of_property_count_u32_elems(np, "reg") != 2 ||
	    of_address_to_resource(np, 0, &res) || res.start != bells ||
	    resource_size(&res) != SZ_4K ||
	    region_intersects(bells, SZ_4K, IORESOURCE_SYSTEM_RAM,
			      IORES_DESC_NONE) != REGION_DISJOINT)
		return -EINVAL;
	rc = gerda_reserved_window(np, base, SZ_16K, &res);
	if (rc)
		return rc;
	if (!request_mem_region(base, SZ_16K, "gerda-isc-control"))
		return -EBUSY;
	l->control_base = base;
	/* Match CPU 0's MMU alias (0x00204000 -> PA 0x00104000, section attr
	 * 0x0001100e = Normal WB-WA Shareable) and stock iscdrv.ko (+0xd9c:
	 * __arm_ioremap(..., MT_MEMORY_RW)) so SCU coherency and ldrexb/strexb
	 * share identical attributes on both CPUs.
	 */
	l->control = memremap(base, SZ_16K, MEMREMAP_WB);
	if (!l->control)
		return -ENOMEM;
	l->notify = of_io_request_and_map(np, 0, "gerda-isc-bells");
	if (IS_ERR(l->notify)) {
		rc = PTR_ERR(l->notify);
		l->notify = NULL;
		return rc;
	}
	l->bell_base = bells;
	return 0;
}

static int virtual_peer(struct isc_link *l)
{
	struct isc_control *c;
	int base, i, rc;

	if (!of_machine_is_compatible("arm,vexpress,v2p-ca9"))
		return -ENODEV;
	l->loopback = true;
	if (of_machine_is_compatible("panasonic,gerdac-hwe")) {
		struct device_node *np;

		np = of_find_compatible_node(NULL, NULL, "avh,gerda-isc-vexpress");
		if (!np)
			return -ENODEV;
		rc = map_link(l, np);
		of_node_put(np);
		if (rc)
			return rc;
		c = l->control;
		memset(c, 0, SZ_16K);
		writel(0, l->notify + BELL_SEND);
		writel(0, l->notify + BELL_ACK);
	} else {
		c = kzalloc(SZ_16K, GFP_KERNEL);
		if (!c)
			return -ENOMEM;
		l->control = c;
	}
	c->signature = 0x1062;
	c->count = 2;
	for (i = 0; i < 2; i++) {
		struct ring *ring;

		c->offset[i] = sizeof(*c) + i * (sizeof(*ring) + SZ_4K);
		ring = (struct ring *)((u8 *)c + c->offset[i]);
		ring->cpu = i;
		ring->capacity = SZ_4K;
	}
	rc = bind_rings(l);
	if (rc)
		return rc;
	/* The built-in dummy chip owns these descriptors. Setting THIS_MODULE
	 * as owner would make each request_irq pin its own client indefinitely.
	 * No line belongs to the guest GIC.
	 */
	base = __irq_alloc_descs(-1, 1, ISC_BELLS, NUMA_NO_NODE, NULL, NULL);
	if (base < 0)
		return base;
	for (i = 0; i < ISC_BELLS; i++) {
		int irq = base + i;

		l->notice[i].irq = irq;
		irq_set_chip_and_handler(irq, &dummy_irq_chip, handle_simple_irq);
		irq_clear_status_flags(irq, IRQ_NOREQUEST);
		rc = request_irq(irq, notify, IRQF_NO_THREAD, "isc-notify-vm", l);
		if (rc)
			return rc;
		l->registered++;
	}
	return 0;
}

/* Require an explicit integration node AND a reserved, non-aliased control
 * window. No numeric IRQ fallback and no host /dev/mem access. */
static int gerda_peer(struct isc_link *l, struct device_node *np)
{
	static const unsigned int ids[ISC_BELLS] = { 235, 236, 253, 254, 255 };
	int i, rc;

	/* isc_start +0xe18 selects the local FIFO by MPIDR[1:0]. This
	 * binding only describes Linux on CPU 1 with the controller on 0.
	 */
	if ((read_cpuid_mpidr() & 3) != 1 || !of_device_is_available(np) ||
	    of_irq_count(np) != ARRAY_SIZE(bell))
		return -ENODEV;
	rc = map_link(l, np);
	if (rc)
		return rc;
	rc = bind_rings(l);
	if (rc)
		return rc;
	for (i = 0; i < ARRAY_SIZE(bell); i++) {
		struct irq_data *data;
		int irq = of_irq_get(np, i);

		if (irq <= 0)
			return irq ?: -EINVAL;
		data = irq_get_irq_data(irq);
		if (!data || irqd_to_hwirq(data) != ids[i] ||
		    irqd_get_trigger_type(data) != IRQ_TYPE_LEVEL_HIGH)
			return -EINVAL;
		l->notice[i].irq = irq;
	}
	for (i = 0; i < ARRAY_SIZE(bell); i++) {
		rc = request_irq(l->notice[i].irq, notify, 0, "isc-notify", l);
		if (rc)
			return rc;
		l->registered++;
	}
	return 0;
}

int isc_link_open(struct isc_link *l, bool vm)
{
	struct device_node *np;
	int i, rc;

	for (i = 0; i < ISC_BELLS; i++) {
		init_waitqueue_head(&l->notice[i].wait);
		atomic_set(&l->notice[i].count, 0);
	}
	if (vm) {
		rc = virtual_peer(l);
	} else {
		if (!of_machine_is_compatible("panasonic,gerdac-hwe") ||
		    of_machine_is_compatible("arm,vexpress,v2p-ca9"))
			return -ENODEV;
		np = of_find_compatible_node(NULL, NULL, "panasonic,gerda-isc");
		if (!np)
			return -ENODEV;
		rc = gerda_peer(l, np);
		of_node_put(np);
	}
	if (rc)
		isc_link_close(l);
	return rc;
}

void isc_link_close(struct isc_link *l)
{
	while (l->registered)
		free_irq(l->notice[--l->registered].irq, l);
	if (l->loopback && l->notice[0].irq > 0)
		irq_free_descs(l->notice[0].irq, ISC_BELLS);
	if (l->notify) {
		iounmap(l->notify);
		release_mem_region(l->bell_base, SZ_4K);
	}
	if (l->control_base) {
		if (l->control)
			memunmap(l->control);
		release_mem_region(l->control_base, SZ_16K);
	} else {
		kfree(l->control);
	}
}

/* isc_send selects BIT(destination) in byte 8. The synchronous VM peer
 * also writes the return FIFO, reserving both bits in one operation.
 */
static u8 tx_mask(const struct isc_link *l)
{
	return l->loopback ? BIT(0) | BIT(1) : BIT(0);
}

int isc_shared_lock(u8 *lock, u8 mask)
{
	unsigned int retry;

	/* Bound contention even in the IRQ-disabled TX path. */
	mb();
	for (retry = 0; retry < 1024; retry++) {
		u8 old = READ_ONCE(*lock);

		if (!(old & mask) && cmpxchg(lock, old, old | mask) == old) {
			mb();
			return 0;
		}
		cpu_relax();
	}
	return -4;
}

int isc_tx_lock(struct isc_link *l)
{
	return isc_shared_lock(l->control->lock, tx_mask(l));
}

void isc_tx_finish(struct isc_link *l, unsigned int notification)
{
	if (notification) {
		unsigned int i = notification - 1;

		/* Publish the whole record before ringing the doorbell. */
		wmb();
		if (l->notify)
			writel(bell[i], l->notify + BELL_SEND);
		if (l->loopback) {
			l->vm_send = l->notify ? readl(l->notify + BELL_SEND) : bell[i];
			if (generic_handle_irq_safe(l->notice[i].irq))
				pr_warn_ratelimited("isc: failed to deliver VM notification %u\n",
						    notification);
		}
	}
	isc_shared_unlock(l->control->lock, tx_mask(l));
}

void isc_shared_unlock(u8 *lock, u8 mask)
{
	u8 old;

	/* Match the system-wide barriers around the ARM byte unlock. */
	mb();
	do {
		old = READ_ONCE(*lock);
	} while (cmpxchg(lock, old, old & ~mask) != old);
	/* Complete the byte unlock before returning to the caller. */
	mb();
}
