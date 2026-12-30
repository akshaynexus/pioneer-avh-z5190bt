// SPDX-License-Identifier: GPL-2.0-only
/*
 * Gerda-C's non-DT GPIO controller. The 3.14 machine file provides the
 * resource at 0x9c016000. Keep the driver unregistered until ownership of
 * the lines, board startup and IRQ routing are established.
 */
#include <linux/gpio/driver.h>
#include <linux/io.h>
#include <linux/of.h>
#include <linux/platform_device.h>
#include <linux/spinlock.h>

#define GERDA_GPIO_PHYS		0x9c016000
#define GERDA_GPIO_SIZE		0xa0
#define GERDA_GPIO_COUNT	195
#define GERDA_INPUT_ENABLE	0x00
#define GERDA_INPUT_VALUE	0x40
#define GERDA_OUTPUT_VALUE	0x60
#define GERDA_OUTPUT_ENABLE	0x80

struct gerda_gpio {
	struct gpio_chip chip;
	void __iomem *base;
	raw_spinlock_t lock;
};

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

	raw_spin_lock_irqsave(&gpio->lock, flags);
	gerda_gpio_write(gpio->base, pin, value);
	raw_spin_unlock_irqrestore(&gpio->lock, flags);
	return 0;
}

static int gerda_gpio_input(struct gpio_chip *chip, unsigned int pin)
{
	struct gerda_gpio *gpio = gpiochip_get_data(chip);
	unsigned long flags;

	raw_spin_lock_irqsave(&gpio->lock, flags);
	gerda_gpio_mode(gpio->base, pin, false);
	raw_spin_unlock_irqrestore(&gpio->lock, flags);
	return 0;
}

static int gerda_gpio_output(struct gpio_chip *chip, unsigned int pin, int value)
{
	struct gerda_gpio *gpio = gpiochip_get_data(chip);
	unsigned long flags;

	raw_spin_lock_irqsave(&gpio->lock, flags);
	/* The 8.11 direction callback left the latch unchanged. Honor the
	 * gpiolib initial value using the separate stock set sequence first.
	 */
	gerda_gpio_write(gpio->base, pin, value);
	gerda_gpio_mode(gpio->base, pin, true);
	raw_spin_unlock_irqrestore(&gpio->lock, flags);
	return 0;
}

static int gerda_gpio_probe(struct platform_device *pdev)
{
	struct device *dev = &pdev->dev;
	struct gerda_gpio *gpio;
	struct resource *res;

	if (!of_machine_is_compatible("panasonic,gerdac-hwe"))
		return -ENODEV;
	res = platform_get_resource(pdev, IORESOURCE_MEM, 0);
	if (!res || res->start != GERDA_GPIO_PHYS || resource_size(res) != GERDA_GPIO_SIZE)
		return -EINVAL;

	gpio = devm_kzalloc(dev, sizeof(*gpio), GFP_KERNEL);
	if (!gpio)
		return -ENOMEM;
	gpio->base = devm_ioremap_resource(dev, res);
	if (IS_ERR(gpio->base))
		return PTR_ERR(gpio->base);

	raw_spin_lock_init(&gpio->lock);
	gpio->chip = (struct gpio_chip) {
		.label = "gerdac-gpio",
		.parent = dev,
		.base = 0,
		.ngpio = GERDA_GPIO_COUNT,
		.get = gerda_gpio_get,
		.set = gerda_gpio_set,
		.get_direction = gerda_gpio_get_direction,
		.direction_input = gerda_gpio_input,
		.direction_output = gerda_gpio_output,
	};
	return devm_gpiochip_add_data(dev, &gpio->chip, gpio);
}

/* There is no GPIO node in the original Gerda DT. Do not bind a different
 * controller via a fabricated compatible or run power-off pin sequences.
 */
static struct platform_driver gerda_gpio_driver __used = {
	.driver = {
		.name = "gerdac-gpio",
	},
	.probe = gerda_gpio_probe,
};
