// SPDX-License-Identifier: GPL-2.0-only
/* The 8.11 machine descriptor at Image+0x5ade70 names a single DT board. */
#include <linux/init.h>
#include <linux/kernel.h>
#include <linux/of_fdt.h>
#include <asm/mach/arch.h>
#include <asm/mach/map.h>
#include "gerda-l2.h"

static const char *const gerda_dt_match[] __initconst = {
	"panasonic,gerdac-hwe",
	NULL,
};

static void __init gerda_map_io(void)
{
	debug_ll_io_init();
	/* The uncached alias of the first RAM page drains cache commands. The
	 * VExpress fixture shares this descriptor but not the controller.
	 */
	if (!of_flat_dt_is_compatible(of_get_flat_dt_root(), "arm,vexpress"))
		gerda_l2_map_io();
}

/*
 * Use the ARM OF defaults for irqchip_init(), of_clk_init(), timer_probe()
 * and platform population. The stock tree describes one CPU and no
 * secondary release method. Leave SMP, restart and board pin programming
 * alone. In particular, keep both PL310 auxiliary fields zero so init_IRQ()
 * skips the unrelated L2X0 setup.
 */
DT_MACHINE_START(AVH_GERDA_C, "Panasonic GERDA-C (Device Tree)")
	.dt_compat = gerda_dt_match,
	.map_io = gerda_map_io,
MACHINE_END
