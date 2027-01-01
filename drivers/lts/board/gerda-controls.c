// SPDX-License-Identifier: GPL-2.0-only
/* Shared Gerda system controls. Clients must first validate all DT resources.
 * Only process context probe, teardown and VPU ioctl paths take this lock.
 */
#include <linux/gerda-controls.h>
#include <linux/io.h>
#include <linux/ioport.h>
#include <linux/mm.h>
#include <linux/mutex.h>
#include <linux/of.h>
#include "panasonic_shared.h"

static DEFINE_MUTEX(controls_lock);
static void __iomem *words[PAN_WORDS];

static int claim(void *ctx, unsigned int i)
{
	u32 addr = pan_words[i].address;

	if (region_intersects(addr, 4, IORESOURCE_SYSTEM_RAM, IORES_DESC_NONE) != REGION_DISJOINT ||
	    !request_mem_region(addr, 4, "gerda-controls"))
		return -EBUSY;
	words[i] = ioremap(addr, 4);
	if (!words[i]) {
		release_mem_region(addr, 4);
		return -ENOMEM;
	}
	return 0;
}

static void drop(void *ctx, unsigned int i)
{
	iounmap(words[i]);
	words[i] = NULL;
	release_mem_region(pan_words[i].address, 4);
}

static void __iomem *lookup(enum pan_bank bank, unsigned int reg)
{
	unsigned int i;

	lockdep_assert_held(&controls_lock);
	for (i = 0; i < PAN_WORDS; i++)
		if (pan_words[i].bank == bank && pan_words[i].reg == reg)
			return words[i];
	return NULL;
}

static u32 control_read(void *ctx, enum pan_bank bank, unsigned int reg)
{
	void __iomem *word = lookup(bank, reg);

	return WARN_ON_ONCE(!word) ? 0 : readl(word);
}

static void control_write(void *ctx, enum pan_bank bank, unsigned int reg, u32 value)
{
	void __iomem *word = lookup(bank, reg);

	if (!WARN_ON_ONCE(!word))
		writel(value, word);
}

static struct pan_domain controls = {
	.io = { .read = control_read, .write = control_write },
	.claim = claim, .drop = drop,
};

static int acquire(unsigned int user)
{
	if (!of_machine_is_compatible("panasonic,gerdac-hwe") ||
	    of_machine_is_compatible("arm,vexpress,v2p-ca9"))
		return -ENODEV;
	guard(mutex)(&controls_lock);
	return pan_join(&controls, user);
}

int gerda_usb_get(unsigned int port)
{
	return port > 1 ? -EINVAL : acquire(BIT(port));
}
EXPORT_SYMBOL_GPL(gerda_usb_get);

void gerda_usb_put(unsigned int port)
{
	guard(mutex)(&controls_lock);
	if (!WARN_ON_ONCE(port > 1))
		pan_leave(&controls, BIT(port));
}
EXPORT_SYMBOL_GPL(gerda_usb_put);

int gerda_vpu_clock_get(void)
{
	return acquire(PAN_VIDEO);
}
EXPORT_SYMBOL_GPL(gerda_vpu_clock_get);

void gerda_vpu_clock_put(void)
{
	guard(mutex)(&controls_lock);
	pan_leave(&controls, PAN_VIDEO);
}
EXPORT_SYMBOL_GPL(gerda_vpu_clock_put);

u32 gerda_vpu_clock_set(bool enabled)
{
	guard(mutex)(&controls_lock);
	if (WARN_ON_ONCE(!(controls.users & PAN_VIDEO)))
		return 0;
	return pan_video_clock(&controls, enabled);
}
EXPORT_SYMBOL_GPL(gerda_vpu_clock_set);
