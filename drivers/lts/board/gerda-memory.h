/* SPDX-License-Identifier: GPL-2.0-only */
#ifndef GERDA_MEMORY_H
#define GERDA_MEMORY_H

#include <linux/ioport.h>
#include <linux/mm.h>
#include <linux/of_address.h>
#include <linux/of_reserved_mem.h>

/*
 * Controller addresses are not proof that Linux owns those bytes. Require
 * a single exact ARM32 reservation outside System RAM and let the caller
 * claim it exclusively before mapping. These trees use one-cell addresses
 * and lengths. A second range or an allocator pool is never accepted.
 */
static inline int gerda_reserved_window(struct device_node *np, u32 base,
					u32 size, struct resource *res)
{
	struct device_node *shared;
	struct reserved_mem *mem;

	if (!of_device_is_available(np) ||
	    of_property_count_u32_elems(np, "memory-region") != 1)
		return -ENODEV;
	shared = of_parse_phandle(np, "memory-region", 0);
	if (!shared)
		return -ENODEV;
	mem = of_device_is_available(shared) &&
	      of_property_read_bool(shared, "no-map") &&
	      !of_property_read_bool(shared, "reusable") &&
	      of_property_count_u32_elems(shared, "reg") == 2 &&
	      !of_address_to_resource(shared, 0, res) ?
	      of_reserved_mem_lookup(shared) : NULL;
	of_node_put(shared);
	if (!mem || mem->base != base || mem->size != size ||
	    res->start != base || resource_size(res) != size ||
	    region_intersects(base, size, IORESOURCE_SYSTEM_RAM,
			      IORES_DESC_NONE) != REGION_DISJOINT)
		return -EINVAL;
	return 0;
}

#endif
