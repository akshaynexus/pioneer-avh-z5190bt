// SPDX-License-Identifier: GPL-2.0-only
/* Shared Gerda system controls. Clients must first validate all DT resources.
 * Only process context probe, teardown and VPU ioctl paths take this lock.
 */
#include <linux/delay.h>
#include <linux/gerda-controls.h>
#include <linux/io.h>
#include <linux/ioport.h>
#include <linux/mm.h>
#include <linux/mutex.h>
#include <linux/of.h>
#include "panasonic_host.h"
#include "panasonic_shared.h"

static DEFINE_MUTEX(controls_lock);
DEFINE_RAW_SPINLOCK(gerda_pin_lock);
EXPORT_SYMBOL_GPL(gerda_pin_lock);
DEFINE_SPINLOCK(gerda_phy_lock);
EXPORT_SYMBOL_GPL(gerda_phy_lock);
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

/* These words belong to another driver's window: the UDC claims both PHYs,
 * EHCI its own registers and gpiolib the pins. Map them without a second
 * claim and hold the matching lock around each update.
 */
static const unsigned int host_map[] = {
	PAN_PHY0, PAN_PHY0 + 4, PAN_PHY1, PAN_PHY1 + 4,
	0x9c03b000, 0x9c00a140, 0x9c03a140,
	0x9c01614c, 0x9c016088, 0x9c016068,
};
static void __iomem *host_words[ARRAY_SIZE(host_map)];

static void __iomem *host_lookup(unsigned int addr)
{
	unsigned int i;

	for (i = 0; i < PAN_WORDS; i++)
		if (pan_words[i].address == addr)
			return words[i];
	for (i = 0; i < ARRAY_SIZE(host_map); i++)
		if (host_map[i] == addr)
			return host_words[i];
	return NULL;
}

static u32 host_read(void *ctx, unsigned int addr)
{
	return readl(host_lookup(addr));
}

static void host_write(void *ctx, unsigned int addr, u32 value)
{
	writel(value, host_lookup(addr));
}

static void host_sleep(void *ctx, unsigned int ms)
{
	/* The PHY lock is dropped here. No update spans the wait. */
	spin_unlock_irq(&gerda_phy_lock);
	msleep(ms);
	spin_lock_irq(&gerda_phy_lock);
}

static const struct pan_host_io host_io = {
	.read = host_read, .write = host_write, .sleep = host_sleep,
};

static void host_unmap(void)
{
	unsigned int i;

	for (i = 0; i < ARRAY_SIZE(host_map); i++) {
		if (host_words[i])
			iounmap(host_words[i]);
		host_words[i] = NULL;
	}
}

/* Both EHCI ports start and stop together, once per module load as in 8.11. */
int gerda_host_get(void)
{
	unsigned int i;
	int ret;

	ret = acquire(PAN_HOST);
	if (ret)
		return ret;
	guard(mutex)(&controls_lock);
	for (i = 0; i < ARRAY_SIZE(host_map); i++) {
		host_words[i] = ioremap(host_map[i], 4);
		if (!host_words[i]) {
			host_unmap();
			pan_leave(&controls, PAN_HOST);
			return -ENOMEM;
		}
	}
	spin_lock_irq(&gerda_phy_lock);
	pan_host_start(&host_io);
	spin_unlock_irq(&gerda_phy_lock);
	return 0;
}
EXPORT_SYMBOL_GPL(gerda_host_get);

/* Call only after both ports have been removed. */
void gerda_host_put(void)
{
	guard(mutex)(&controls_lock);
	if (WARN_ON_ONCE(!(controls.users & PAN_HOST)))
		return;
	spin_lock_irq(&gerda_phy_lock);
	pan_host_stop(&host_io);
	spin_unlock_irq(&gerda_phy_lock);
	host_unmap();
	pan_leave(&controls, PAN_HOST);
}
EXPORT_SYMBOL_GPL(gerda_host_put);

void gerda_host_pins(unsigned int port)
{
	unsigned long flags;

	guard(mutex)(&controls_lock);
	if (WARN_ON_ONCE(port > 1 || !(controls.users & PAN_HOST)))
		return;
	raw_spin_lock_irqsave(&gerda_pin_lock, flags);
	pan_host_port(&host_io, port);
	raw_spin_unlock_irqrestore(&gerda_pin_lock, flags);
}
EXPORT_SYMBOL_GPL(gerda_host_pins);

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
