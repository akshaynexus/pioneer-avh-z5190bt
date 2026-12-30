// SPDX-License-Identifier: GPL-2.0-only
// Gerda-C ISC control page and doorbells. Never infer a Linux IRQ number
// from an old kernel's virtual IRQs. The stock FDT lacks the IRQ mapping.
#include <linux/ioport.h>
#include <linux/module.h>
#include <linux/of_address.h>
#include <linux/of_irq.h>
#include <linux/of_reserved_mem.h>
#include <linux/sizes.h>
#include <linux/slab.h>
#include "peer.h"

#define CONTROL_BASE 0x00104000
#define BELL_BASE    0x60400000
#define BELL_SEND    0x11c
#define BELL_ACK     0x19c

static const u32 bell[] = { BIT(11), BIT(12), BIT(29), BIT(30), BIT(31) };
static_assert(sizeof(struct isc_control) == 16);
static_assert(offsetof(struct isc_control, lock) == 8);
static_assert(offsetof(struct ring, data) == 12);

static irqreturn_t notify(int irq, void *data)
{
	struct isc_link *l = data;
	int i;

	for (i = 0; i < ARRAY_SIZE(bell); i++) {
		if (l->irq[i] == irq) {
			writel(bell[i], l->notify + BELL_ACK);
			wake_up_interruptible(&receivers);
			return IRQ_HANDLED;
		}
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

static int virtual_peer(struct isc_link *l)
{
	struct isc_control *c;
	int i;

	if (!of_machine_is_compatible("arm,vexpress,v2p-ca9"))
		return -ENODEV;
	c = kzalloc(SZ_16K, GFP_KERNEL);
	if (!c)
		return -ENOMEM;
	l->control = c;
	l->loopback = true;
	c->signature = 0x1062;
	c->count = 2;
	for (i = 0; i < 2; i++) {
		struct ring *ring;

		c->offset[i] = sizeof(*c) + i * (sizeof(*ring) + SZ_4K);
		ring = (struct ring *)((u8 *)c + c->offset[i]);
		ring->cpu = i;
		ring->capacity = SZ_4K;
	}
	return bind_rings(l);
}

/* Require an explicit integration node AND a reserved, non-aliased control
 * window. No numeric IRQ fallback and no host /dev/mem access. */
static int gerda_peer(struct isc_link *l, struct device_node *np)
{
	struct reserved_mem *mem;
	struct device_node *shared;
	struct resource res;
	int i, rc;

	if (!of_device_is_available(np) ||
	    of_address_to_resource(np, 0, &res) || res.start != BELL_BASE ||
	    resource_size(&res) != SZ_4K || of_irq_count(np) != ARRAY_SIZE(bell))
		return -ENODEV;
	shared = of_parse_phandle(np, "memory-region", 0);
	if (!shared)
		return -ENODEV;
	mem = of_property_read_bool(shared, "no-map") ? of_reserved_mem_lookup(shared) : NULL;
	of_node_put(shared);
	if (!mem || mem->base != CONTROL_BASE || mem->size != SZ_16K)
		return -EINVAL;
	l->control = memremap(mem->base, mem->size, MEMREMAP_WC);
	if (!l->control)
		return -ENOMEM;
	rc = bind_rings(l);
	if (rc)
		return rc;
	l->notify = of_io_request_and_map(np, 0, "gerda-isc");
	if (IS_ERR(l->notify)) {
		rc = PTR_ERR(l->notify);
		l->notify = NULL;
		return rc;
	}
	for (i = 0; i < ARRAY_SIZE(bell); i++) {
		int irq = of_irq_get(np, i);

		if (irq <= 0)
			return irq ?: -EINVAL;
		l->irq[i] = irq;
		rc = request_irq(irq, notify, 0, "isc-notify", l);
		if (rc)
			return rc;
		l->registered++;
	}
	return 0;
}

int isc_link_open(struct isc_link *l, bool vm)
{
	struct device_node *np;
	int rc;

	if (vm) {
		rc = virtual_peer(l);
	} else {
		if (!of_machine_is_compatible("panasonic,gerdac-hwe"))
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
		free_irq(l->irq[--l->registered], l);
	if (l->notify) {
		iounmap(l->notify);
		release_mem_region(BELL_BASE, SZ_4K);
	}
	if (l->loopback)
		kfree(l->control);
	else if (l->control)
		memunmap(l->control);
}

/* Byte 8 bit 0 guards writes to CPU 0. Preserve the peer's other lock bits.
 * A busy peer must not stall Linux forever with local interrupts disabled. */
int isc_tx_lock(struct isc_link *l)
{
	u8 *lock = l->control->lock;
	unsigned int retry;

	for (retry = 0; retry < 1024; retry++) {
		u8 old = READ_ONCE(*lock);

		if (!(old & 1) && cmpxchg(lock, old, old | 1) == old) {
			mb();
			return 0;
		}
		cpu_relax();
	}
	return -4;
}

void isc_tx_finish(struct isc_link *l, unsigned int notification)
{
	u8 *lock = l->control->lock;
	u8 old;

	wmb();
	if (notification && l->notify)
		writel(bell[notification - 1], l->notify + BELL_SEND);
	do {
		old = READ_ONCE(*lock);
	} while (cmpxchg(lock, old, old & ~1) != old);
}
