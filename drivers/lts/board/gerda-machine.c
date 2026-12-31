// SPDX-License-Identifier: GPL-2.0-only
/* The 8.11 machine descriptor at Image+0x5ade70 names a single DT board. */
#include <linux/init.h>
#include <linux/kernel.h>
#include <asm/mach/arch.h>

static const char *const gerda_dt_match[] __initconst = {
	"panasonic,gerdac-hwe",
	NULL,
};

/*
 * Use the ARM OF defaults for irqchip_init(), of_clk_init(), timer_probe()
 * and platform population. The stock tree describes one CPU and no
 * secondary release method. Leave SMP, restart, board pin programming and
 * the vendor cache's uncached alias alone. In particular, keep both PL310
 * auxiliary fields zero so init_IRQ() skips the unrelated L2X0 setup.
 */
DT_MACHINE_START(AVH_GERDA_C, "Panasonic GERDA-C (Device Tree)")
	.dt_compat = gerda_dt_match,
MACHINE_END
