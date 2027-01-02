// SPDX-License-Identifier: GPL-2.0-only
/*
 * Gerda-C's non-DT GPIO controller. The 3.14 machine file provides the
 * resource at 0x9c016000, sets up board pins, holds the power latch and
 * releases it from the backup-off interrupt and from restart. Attach to
 * exactly that layout, or to the VExpress SRAM fixture. The physical
 * node ships disabled: the electrical effect of each pin is unknown.
 */
#include <linux/bitmap.h>
#include <linux/gpio/consumer.h>
#include <linux/gpio/driver.h>
#include <linux/gpio/machine.h>
#include <linux/interrupt.h>
#include <linux/io.h>
#include <linux/irq.h>
#include <linux/of.h>
#include <linux/of_irq.h>
#include <linux/platform_device.h>
#include <linux/reboot.h>
#include <linux/spinlock.h>
#include <linux/gerda-controls.h>

#define GERDA_GPIO_COUNT	195
#define GERDA_LATCH_PIN		150
#define GERDA_BANKS		DIV_ROUND_UP(GERDA_GPIO_COUNT, 32)
#define GERDA_INPUT_ENABLE	0x00
#define GERDA_INPUT_VALUE	0x40
#define GERDA_OUTPUT_VALUE	0x60
#define GERDA_OUTPUT_ENABLE	0x80

static const struct resource gerda_gpio_resource __used =
	DEFINE_RES_MEM_NAMED(0x9c016000, 0xa0, "gerdac-gpio-regs");

struct gerda_gpio {
	struct gpio_chip chip;
	void __iomem *base;
};

/*
 * The machine file makes five read/modify/writes before setting the backup
 * latch. Keep the order even where two writes affect the same data word.
 * The select register is outside the 0xa0-byte GPIO controller.
 */
static noinline void gerda_boot_pins(void __iomem *base, void __iomem *select)
{
	void __iomem *data = base + GERDA_OUTPUT_VALUE + 0x10;
	void __iomem *enable = base + GERDA_OUTPUT_ENABLE + 0x10;
	void __iomem *bank2 = base + GERDA_OUTPUT_VALUE + 0x08;

	writel(readl_relaxed(enable) | BIT(0), enable);
	writel(readl_relaxed(data) | BIT(0), data);
	writel(readl_relaxed(bank2) & ~BIT(7), bank2);
	writel(readl_relaxed(select) | BIT(22), select);
	writel(readl_relaxed(data) | BIT(16), data);
	writel(readl_relaxed(data) | BIT(22), data);
}

static noinline void gerda_backup_off(void __iomem *base)
{
	void __iomem *data = base + GERDA_OUTPUT_VALUE + 0x10;

	writel(readl_relaxed(data) & ~BIT(22), data);
}

/* Exercise one bounded latch clear on VM teardown. Stock has no platform
 * shutdown hook, so the physical device must keep its latch here.
 */
static void gerda_gpio_vm_shutdown(struct platform_device *pdev)
{
	struct gerda_gpio *gpio = platform_get_drvdata(pdev);
	unsigned long flags;

	if (!of_device_is_compatible(pdev->dev.of_node, "pioneer,gerda-gpio-vm"))
		return;
	raw_spin_lock_irqsave(&gerda_pin_lock, flags);
	gerda_backup_off(gpio->base);
	raw_spin_unlock_irqrestore(&gerda_pin_lock, flags);
}

/* Stock repeats this same write until power disappears. Drop the latch
 * under the bank lock and mask the one-shot event. A missing power cut
 * must not trap Linux in an endless hard interrupt.
 */
static irqreturn_t gerda_backup_irq(int irq, void *data)
{
	struct gerda_gpio *gpio = data;

	disable_irq_nosync(irq);
	raw_spin_lock(&gerda_pin_lock);
	gerda_backup_off(gpio->base);
	raw_spin_unlock(&gerda_pin_lock);
	return IRQ_HANDLED;
}

/* 8.11 gerdac_restart is gpio_set_value(150, 0): release the latch. */
static int gerda_gpio_restart(struct sys_off_data *data)
{
	struct gerda_gpio *gpio = data->cb_data;

	/* ARM has already stopped the other CPUs. Do not wait for a lock
	 * that a stopped CPU may have held.
	 */
	gerda_backup_off(gpio->base);
	return NOTIFY_DONE;
}

static void __iomem *gerda_bank(void __iomem *base, unsigned int pin)
{
	return base + 4 * (pin / 32);
}

static noinline int gerda_gpio_direction(void __iomem *base, unsigned int pin)
{
	u32 enable = readl(gerda_bank(base, pin) + GERDA_OUTPUT_ENABLE);

	return enable & BIT(pin % 32) ? GPIO_LINE_DIRECTION_OUT : GPIO_LINE_DIRECTION_IN;
}

static noinline int gerda_gpio_sample(void __iomem *base, unsigned int pin)
{
	void __iomem *bank = gerda_bank(base, pin);
	u32 bit = BIT(pin % 32);
	u32 reg = readl(bank + GERDA_OUTPUT_ENABLE) & bit ?
		  GERDA_OUTPUT_VALUE : GERDA_INPUT_VALUE;

	return !!(readl(bank + reg) & bit);
}

static noinline void gerda_gpio_write(void __iomem *base, unsigned int pin, int value)
{
	void __iomem *addr = gerda_bank(base, pin) + GERDA_OUTPUT_VALUE;
	u32 bit = BIT(pin % 32);
	u32 word = readl(addr);

	writel(value ? word | bit : word & ~bit, addr);
}

static noinline void gerda_gpio_mode(void __iomem *base, unsigned int pin, bool output)
{
	void __iomem *bank = gerda_bank(base, pin);
	void __iomem *disable = bank + (output ? GERDA_INPUT_ENABLE : GERDA_OUTPUT_ENABLE);
	void __iomem *enable = bank + (output ? GERDA_OUTPUT_ENABLE : GERDA_INPUT_ENABLE);
	u32 bit = BIT(pin % 32);

	writel(readl(disable) & ~bit, disable);
	writel(readl(enable) | bit, enable);
}

/* On ARM32 a gpiolib bitmap word covers exactly one bank. Sample only
 * registers needed by the request. Preserve all other bits, including the
 * 29 unused positions in the last bank, even with a dirty bitmap tail.
 */
static noinline void gerda_gpio_banks(void __iomem *base, const unsigned long *mask,
				      unsigned long *bits, bool set)
{
	unsigned int i;

	static_assert(BITS_PER_LONG == 32);
	for (i = 0; i < GERDA_BANKS; i++) {
		void __iomem *bank = base + 4 * i;
		void __iomem *data = bank + GERDA_OUTPUT_VALUE;
		u32 requested = mask[i], value = 0, outputs;

		if (i == GERDA_BANKS - 1)
			requested &= BITMAP_LAST_WORD_MASK(GERDA_GPIO_COUNT);
		if (!requested)
			continue;
		if (set) {
			value = (readl(data) & ~requested) | (bits[i] & requested);
			writel(value, data);
			continue;
		}
		outputs = readl(bank + GERDA_OUTPUT_ENABLE) & requested;
		if (outputs)
			value = readl(data) & outputs;
		if (requested != outputs)
			value |= readl(bank + GERDA_INPUT_VALUE) & (requested & ~outputs);
		bits[i] = (bits[i] & ~requested) | value;
	}
}

static int gerda_gpio_get_multiple(struct gpio_chip *chip, unsigned long *mask,
				   unsigned long *bits)
{
	struct gerda_gpio *gpio = gpiochip_get_data(chip);

	guard(raw_spinlock_irqsave)(&gerda_pin_lock);
	gerda_gpio_banks(gpio->base, mask, bits, false);
	return 0;
}

static int gerda_gpio_set_multiple(struct gpio_chip *chip, unsigned long *mask,
				   unsigned long *bits)
{
	struct gerda_gpio *gpio = gpiochip_get_data(chip);

	/* Blocking writes also covers the interval between gpiochip
	 * registration and reservation of the board-owned line.
	 */
	if (test_bit(GERDA_LATCH_PIN, mask))
		return -EPERM;
	guard(raw_spinlock_irqsave)(&gerda_pin_lock);
	gerda_gpio_banks(gpio->base, mask, bits, true);
	return 0;
}

static int gerda_gpio_get_direction(struct gpio_chip *chip, unsigned int pin)
{
	struct gerda_gpio *gpio = gpiochip_get_data(chip);

	return gerda_gpio_direction(gpio->base, pin);
}

static int gerda_gpio_get(struct gpio_chip *chip, unsigned int pin)
{
	struct gerda_gpio *gpio = gpiochip_get_data(chip);

	return gerda_gpio_sample(gpio->base, pin);
}

static int gerda_gpio_set(struct gpio_chip *chip, unsigned int pin, int value)
{
	struct gerda_gpio *gpio = gpiochip_get_data(chip);
	unsigned long flags;

	if (pin == GERDA_LATCH_PIN)
		return -EPERM;
	raw_spin_lock_irqsave(&gerda_pin_lock, flags);
	gerda_gpio_write(gpio->base, pin, value);
	raw_spin_unlock_irqrestore(&gerda_pin_lock, flags);
	return 0;
}

static int gerda_gpio_input(struct gpio_chip *chip, unsigned int pin)
{
	struct gerda_gpio *gpio = gpiochip_get_data(chip);
	unsigned long flags;

	if (pin == GERDA_LATCH_PIN)
		return -EPERM;
	raw_spin_lock_irqsave(&gerda_pin_lock, flags);
	gerda_gpio_mode(gpio->base, pin, false);
	raw_spin_unlock_irqrestore(&gerda_pin_lock, flags);
	return 0;
}

static int gerda_gpio_output(struct gpio_chip *chip, unsigned int pin, int value)
{
	struct gerda_gpio *gpio = gpiochip_get_data(chip);
	unsigned long flags;

	if (pin == GERDA_LATCH_PIN)
		return -EPERM;
	raw_spin_lock_irqsave(&gerda_pin_lock, flags);
	/* The 8.11 direction callback left the latch unchanged. Honor the
	 * gpiolib initial value using the separate stock set sequence first.
	 */
	gerda_gpio_write(gpio->base, pin, value);
	gerda_gpio_mode(gpio->base, pin, true);
	raw_spin_unlock_irqrestore(&gerda_pin_lock, flags);
	return 0;
}

static void gerda_free_latch(void *data)
{
	gpiochip_free_own_desc(data);
}

static int gerda_backup_source(struct platform_device *pdev, bool vm)
{
	struct device_node *node = pdev->dev.of_node;
	struct irq_data *desc;
	int irq;

	/* Optional dedicated backup signal. The 8.11 board requests ID
	 * 122, rising edge. The isolated VExpress fixture uses SPI 58.
	 */
	if (!of_property_present(node, "interrupts") &&
	    !of_property_present(node, "interrupts-extended"))
		return 0;
	if (of_irq_count(node) != 1)
		return -EINVAL;
	irq = platform_get_irq(pdev, 0);
	if (irq < 0)
		return irq;
	desc = irq_get_irq_data(irq);
	if (!desc || irqd_to_hwirq(desc) != (vm ? 90 : 122) ||
	    irqd_get_trigger_type(desc) != IRQ_TYPE_EDGE_RISING)
		return -EINVAL;
	return irq;
}

static int gerda_gpio_probe(struct platform_device *pdev)
{
	struct device *dev = &pdev->dev;
	struct gerda_gpio *gpio;
	struct gpio_desc *latch;
	struct resource *res, *mux;
	void __iomem *select;
	int irq, ret;
	bool vm;

	if (!of_machine_is_compatible("panasonic,gerdac-hwe"))
		return -ENODEV;
	vm = of_device_is_compatible(dev->of_node, "pioneer,gerda-gpio-vm");
	if (vm != of_machine_is_compatible("arm,vexpress,v2p-ca9"))
		return -ENODEV;
	res = platform_get_resource(pdev, IORESOURCE_MEM, 0);
	mux = platform_get_resource(pdev, IORESOURCE_MEM, 1);
	/* The VM skips the boot monitor and the two serial fixture pages. */
	if (!res || res->start != (vm ? 0x48003000 : gerda_gpio_resource.start) ||
	    resource_size(res) != resource_size(&gerda_gpio_resource) ||
	    !mux || mux->start != (vm ? 0x48003108 : 0x9c016108) ||
	    resource_size(mux) != 4 ||
	    platform_get_resource(pdev, IORESOURCE_MEM, 2))
		return -EINVAL;
	irq = gerda_backup_source(pdev, vm);
	if (irq < 0)
		return irq;

	gpio = devm_kzalloc(dev, sizeof(*gpio), GFP_KERNEL);
	if (!gpio)
		return -ENOMEM;
	gpio->base = devm_ioremap_resource(dev, res);
	if (IS_ERR(gpio->base))
		return PTR_ERR(gpio->base);

	select = devm_ioremap_resource(dev, mux);
	if (IS_ERR(select))
		return PTR_ERR(select);

	gerda_boot_pins(gpio->base, select);
	platform_set_drvdata(pdev, gpio);
	gpio->chip = (struct gpio_chip) {
		.label = "gerdac-gpio",
		.parent = dev,
		.base = 0, /* 8.11 numbers these lines 0 to 194. */
		.ngpio = GERDA_GPIO_COUNT,
		.get = gerda_gpio_get,
		.set = gerda_gpio_set,
		.get_multiple = gerda_gpio_get_multiple,
		.set_multiple = gerda_gpio_set_multiple,
		.get_direction = gerda_gpio_get_direction,
		.direction_input = gerda_gpio_input,
		.direction_output = gerda_gpio_output,
	};
	ret = devm_gpiochip_add_data(dev, &gpio->chip, gpio);
	if (ret)
		return ret;
	/* The machine owns the backup latch for this controller's lifetime.
	 * Keep its boot-time mux and direction.
	 */
	latch = gpiochip_request_own_desc(&gpio->chip, GERDA_LATCH_PIN, "gerdac-backup",
					 GPIO_LOOKUP_FLAGS_DEFAULT, GPIOD_ASIS);
	if (IS_ERR(latch))
		return PTR_ERR(latch);
	ret = devm_add_action_or_reset(dev, gerda_free_latch, latch);
	if (ret)
		return ret;
	ret = devm_register_sys_off_handler(dev, SYS_OFF_MODE_RESTART,
					    SYS_OFF_PRIO_HIGH, gerda_gpio_restart,
					    gpio);
	if (ret || !irq)
		return ret;
	ret = devm_request_irq(dev, irq, gerda_backup_irq,
			       IRQF_TRIGGER_RISING | IRQF_NO_THREAD | IRQF_NO_AUTOEN,
			       "gerdac_backupoff", gpio);
	if (ret)
		return ret;
	/* A GIC normally waits for a second edge to physically mask a
	 * disabled IRQ. The backup source must be masked on its first edge.
	 */
	irq_set_status_flags(irq, IRQ_DISABLE_UNLAZY);
	enable_irq(irq);
	return 0;
}

static const struct of_device_id gerda_gpio_match[] = {
	{ .compatible = "panasonic,gerdac-gpio" },
	{ .compatible = "pioneer,gerda-gpio-vm" },
	{}
};

static struct platform_driver gerda_gpio_driver = {
	.driver = {
		.name = "gerdac-gpio",
		.of_match_table = gerda_gpio_match,
	},
	.probe = gerda_gpio_probe,
	.shutdown = gerda_gpio_vm_shutdown,
};
builtin_platform_driver(gerda_gpio_driver);
