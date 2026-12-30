// SPDX-License-Identifier: GPL-2.0-only
/* Panasonic Gerda-C chained 16-bit clocksource. See README.md for evidence. */
#include <linux/clk.h>
#include <linux/clocksource.h>
#include <linux/io.h>
#include <linux/of_address.h>
#include <linux/sched_clock.h>

static void __iomem *timer_base;

static u64 notrace gerda_cycles(void)
{
	u16 high, low;

	/* Do not combine halves sampled on opposite sides of a borrow. */
	do {
		high = readl(timer_base + 0x50);
		low = readl(timer_base + 0x10);
	} while (high != (u16)readl(timer_base + 0x50));

	return ~(((u32)high << 16) | low);
}

static u64 gerda_read(struct clocksource *cs)
{
	return gerda_cycles();
}

static struct clocksource gerda_cs = {
	.name = "gerda_clocksource",
	.rating = 300,
	.read = gerda_read,
	.mask = CLOCKSOURCE_MASK(32),
	.flags = CLOCK_SOURCE_IS_CONTINUOUS,
};

static noinline void __init gerda_program(void __iomem *base)
{
	/* Both writes to +0x40 and their order matter. */
	writel(0x140, base);
	writel(0x004, base + 0x20);
	writel(0x142, base + 0x40);
	writel(0x182, base + 0x40);
	writel(0x180, base);
}

static int __init gerda_timer_init(struct device_node *np)
{
	struct resource reg;
	struct clk *clk;
	unsigned long rate;
	int err;

	if (!of_machine_is_compatible("panasonic,gerdac-hwe") || timer_base)
		return -ENODEV;
	if (of_address_to_resource(np, 0, &reg) ||
	    reg.start != 0x9c053400 || resource_size(&reg) != 0x80)
		return -EINVAL;

	clk = of_clk_get(np, 0);
	if (IS_ERR(clk))
		return PTR_ERR(clk);
	err = clk_prepare_enable(clk);
	if (err)
		goto put;
	rate = clk_get_rate(clk);
	if (rate != 100000000) {
		err = -EINVAL;
		goto disable;
	}
	timer_base = of_iomap(np, 0);
	if (!timer_base) {
		err = -ENOMEM;
		goto disable;
	}

	gerda_program(timer_base);

	err = clocksource_register_hz(&gerda_cs, rate);
	if (!err) {
		sched_clock_register(gerda_cycles, 32, rate);
		return 0;
	}
	iounmap(timer_base);
	timer_base = NULL;
disable:
	clk_disable_unprepare(clk);
put:
	clk_put(clk);
	return err;
}
TIMER_OF_DECLARE(gerda_timer, "panasonic,gerda-timer", gerda_timer_init);
