// SPDX-License-Identifier: GPL-2.0-only
/*
 * Gerda-C outer cache. This is Panasonic's shared system cache, not a PL310.
 * CPU 0 owns it: the 8.11 controller invalidates it, splits its ways and
 * writes 0x02360001 to the control register (0x201004b0) before it releases
 * CPU 1. Linux only attaches maintenance operations. It never resets the
 * cache, changes the way split at +0xc00 or writes the control register.
 *
 * All cache MMIO must be relaxed. ARM's writel() uses wmb() which may
 * itself dispatch to outer_cache.sync, causing recursion here.
 */
#include <linux/init.h>
#include <linux/io.h>
#include <linux/kstrtox.h>
#include <linux/of_address.h>
#include <linux/printk.h>
#include <linux/sizes.h>
#include <asm/mach/map.h>
#include <asm/outercache.h>
#include "gerda-l2.h"

#define GERDA_LINE		128U
#define GERDA_ALIAS		0xfe000000
#define GERDA_CTRL		0x000
#define GERDA_SYNC_FIRST	0x240
#define GERDA_SYNC_LAST		0x244
#define GERDA_QUEUE_OP		0x248
#define GERDA_QUEUE_ADDR	0x24c
#define GERDA_QUEUE_SIZE	0x250
#define GERDA_QUEUE_MASK	0x254
#define GERDA_QUEUE_RESULT	0x25c
#define GERDA_DONE(slot)	(0x2c0 + 4 * (slot))

#define GERDA_INV		0
#define GERDA_CLEAN		1
#define GERDA_FLUSH		2
#define GERDA_ALL		BIT(17)

static_assert(ARCH_DMA_MINALIGN >= GERDA_LINE);

static void __iomem *gerda_l2_base;
static void __iomem *gerda_drain;

static noinline void gerda_l2_sync(void)
{
	dsb(sy);
	writel_relaxed(1, gerda_l2_base + GERDA_SYNC_FIRST);
	readl_relaxed(gerda_l2_base + GERDA_SYNC_FIRST);
	writel_relaxed(9, gerda_l2_base + GERDA_SYNC_LAST);
	readl_relaxed(gerda_l2_base + GERDA_SYNC_LAST);
}

static void gerda_l2_queue(u32 op, u32 addr, u32 arg, u32 reg)
{
	void __iomem *base = gerda_l2_base;
	unsigned long flags;
	u32 result, slot;

	/* 8.11 restores interrupts between attempts and before polling the
	 * completion slot. A rejected transaction must be resubmitted whole.
	 */
	do {
		raw_local_irq_save(flags);
		writel_relaxed(op, base + GERDA_QUEUE_OP);
		if (!(op & GERDA_ALL)) {
			writel_relaxed(addr, base + GERDA_QUEUE_ADDR);
			writel_relaxed(arg, base + reg);
		}
		result = readl_relaxed(base + GERDA_QUEUE_RESULT);
		raw_local_irq_restore(flags);
	} while (result & 3);

	slot = (result >> 8) & 3;
	while (!(readl_relaxed(base + GERDA_DONE(slot)) & BIT(2)))
		cpu_relax();
	writel_relaxed(BIT(2), base + GERDA_DONE(slot));
}

static void gerda_l2_lines(u32 start, u32 end, u32 op)
{
	u32 addr = round_down(start, GERDA_LINE);
	u32 bytes = round_up(end, GERDA_LINE) - addr;

	dsb(sy);
	if (op & GERDA_ALL)
		gerda_l2_queue(op, 0, 0, 0);
	while (bytes) {
		u32 n = min(bytes, (u32)SZ_4M - GERDA_LINE);

		gerda_l2_queue(op, addr, n, GERDA_QUEUE_SIZE);
		bytes -= n;
		addr += n;
	}
	gerda_l2_sync();
	readl_relaxed(gerda_drain);
}

static void gerda_l2_mask(u32 addr, u32 bytes, u32 op)
{
	gerda_l2_queue(op, addr, -bytes, GERDA_QUEUE_MASK);
	gerda_l2_sync();
}

/* The stock controller takes explicit sizes for sub-MiB ends and aligned
 * power-of-two masks for the interior. The two sides of the highest
 * differing bit must retain their original order and command sizes.
 */
static void gerda_l2_range(u32 start, u32 end, u32 op)
{
	u32 split;

	if (end <= start)
		return;
	if (!IS_ALIGNED(start, SZ_1M)) {
		u32 next = round_up(start, SZ_1M);

		if (!next || next >= end) {
			gerda_l2_lines(start, end, op);
			return;
		}
		gerda_l2_lines(start, next, op);
		start = next;
	}
	if (!IS_ALIGNED(end, SZ_1M)) {
		u32 prev = round_down(end, SZ_1M);

		gerda_l2_lines(prev, end, op);
		end = prev;
		if (end == start)
			return;
	}
	/* Full aligned regions use flush even for the stock invalidate path. */
	if (op == GERDA_INV)
		op = GERDA_FLUSH;

	dsb(sy);
	split = end & (~0U << __fls(start ^ end));
	while (start < split) {
		u32 bytes = BIT(__ffs(start ^ split));

		gerda_l2_mask(start, bytes, op);
		start += bytes;
	}
	while (start < end) {
		u32 bytes = BIT(__fls(start ^ end));

		gerda_l2_mask(start, bytes, op);
		start += bytes;
	}
	readl_relaxed(gerda_drain);
}

static void gerda_l2_inv(unsigned long start, unsigned long end)
{
	if (end <= start)
		return;
	if (!IS_ALIGNED(start, GERDA_LINE)) {
		start = round_down(start, GERDA_LINE);
		gerda_l2_lines(start, start + GERDA_LINE, GERDA_FLUSH);
		start += GERDA_LINE;
		if (!start || end <= start) {
			gerda_l2_sync();
			return;
		}
	}
	if (!IS_ALIGNED(end, GERDA_LINE)) {
		end = round_down(end, GERDA_LINE);
		gerda_l2_lines(end, end + GERDA_LINE, GERDA_FLUSH);
		if (end <= start) {
			gerda_l2_sync();
			return;
		}
	}
	gerda_l2_range(start, end, GERDA_INV);
}

static void gerda_l2_clean(unsigned long start, unsigned long end)
{
	gerda_l2_range(start, end, GERDA_CLEAN);
}

static void gerda_l2_flush(unsigned long start, unsigned long end)
{
	gerda_l2_range(start, end, GERDA_FLUSH);
}

static void gerda_l2_flush_all(void)
{
	gerda_l2_lines(0, 0, GERDA_ALL | GERDA_FLUSH);
}

/* The 8.11 kernel would invalidate and enable a disabled cache. Kept for the
 * comparison only, since that would discard lines CPU 0 may own.
 */
static noinline void __init __used gerda_l2_enable(void)
{
	void __iomem *ctrl = gerda_l2_base + GERDA_CTRL;

	if (!(readl_relaxed(ctrl) & BIT(0))) {
		gerda_l2_lines(0, 0, GERDA_ALL | GERDA_INV);
		writel_relaxed(readl_relaxed(ctrl) | BIT(0), ctrl);
		readl_relaxed(ctrl);
	}
}

/* This is the stock map_io mapping of the first physical RAM page. The
 * machine descriptor installs it during paging_init().
 */
static noinline void __init gerda_l2_desc(struct map_desc *map, unsigned long pfn)
{
	map->virtual = GERDA_ALIAS;
	map->pfn = pfn;
	map->length = SZ_4K;
	map->type = MT_UNCACHED;
}

void __init gerda_l2_map_io(void)
{
	struct map_desc map;

	gerda_l2_desc(&map, PHYS_PFN_OFFSET);
	iotable_init(&map, 1);
	gerda_drain = (void __iomem *)GERDA_ALIAS;
}

static bool gerda_l2_wanted __initdata = true;

/* gerda_l2=off is for bench isolation. EHCI then refuses to start. */
static int __init gerda_l2_param(char *arg)
{
	return kstrtobool(arg, &gerda_l2_wanted);
}
early_param("gerda_l2", gerda_l2_param);

static int __init gerda_l2_init(void)
{
	struct device_node *np;
	struct resource res;
	unsigned int i;

	/* No boot fixture has this controller, so their device trees have no
	 * matching node and no drain alias is mapped for them.
	 */
	if (!of_machine_is_compatible("panasonic,gerdac-hwe") || !gerda_drain ||
	    !gerda_l2_wanted)
		return 0;
	if (outer_cache.sync ||
	    outer_cache.inv_range || outer_cache.clean_range ||
	    outer_cache.flush_range || outer_cache.flush_all)
		return -ENODEV;
	np = of_find_compatible_node(NULL, NULL, "panasonic,l2-system-cache");
	if (!np)
		return -ENODEV;
	/* 8.11 resources 0, 1, 2 overlap exactly at the controller base.
	 * All accesses are in the first page, so map that page only once.
	 */
	for (i = 0; i < 3; i++) {
		if (of_address_to_resource(np, i, &res) ||
		    res.start != 0x610c0000 ||
		    resource_size(&res) != (i == 1 ? SZ_8K : SZ_4K)) {
			of_node_put(np);
			return -EINVAL;
		}
	}
	gerda_l2_base = of_iomap(np, 0);
	of_node_put(np);
	if (!gerda_l2_base)
		return -ENOMEM;
	if (!(readl_relaxed(gerda_l2_base + GERDA_CTRL) & BIT(0))) {
		pr_err("gerda-l2: CPU 0 left the system cache off, not attaching\n");
		iounmap(gerda_l2_base);
		gerda_l2_base = NULL;
		return -ENODEV;
	}
	outer_cache.inv_range = gerda_l2_inv;
	outer_cache.clean_range = gerda_l2_clean;
	outer_cache.flush_range = gerda_l2_flush;
	outer_cache.flush_all = gerda_l2_flush_all;
	outer_cache.sync = gerda_l2_sync;
	pr_info("gerda-l2: attached to the running system cache\n");
	return 0;
}
/* Before secondary CPUs, platform devices and the first DMA mapping. */
early_initcall(gerda_l2_init);
