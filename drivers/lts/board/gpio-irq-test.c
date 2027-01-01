// SPDX-License-Identifier: GPL-2.0-only
/* Loaded only by the isolated VExpress board test. Observe the emulated
 * SRAM bank without writing to it. Exercise the registered handler through
 * the GIC, including a second edge while the one-shot source is masked.
 */
#include <linux/interrupt.h>
#include <linux/io.h>
#include <linux/iopoll.h>
#include <linux/irq.h>
#include <linux/module.h>
#include <linux/of.h>
#include <linux/of_platform.h>
#include <linux/platform_device.h>

#define VM_BANK		0x48003000
#define VM_IRQ		90 /* VExpress SPI 58, distinct from physical ID 122 */
#define VM_LATCH	BIT(22)

static int check_irq(int irq, void __iomem *bank)
{
	void __iomem *data = bank + 0x70;
	u32 before = readl(data), after;
	bool masked, pending;
	int ret;

	if ((before & (VM_LATCH | BIT(16) | BIT(0))) != (VM_LATCH | BIT(16) | BIT(0)) ||
	    !(readl(bank + 0x90) & BIT(0)) || (readl(bank + 0x68) & BIT(7)) ||
	    !(readl(bank + 0x108) & VM_LATCH))
		return -EINVAL;
	if (irq_get_irqchip_state(irq, IRQCHIP_STATE_MASKED, &masked) || masked)
		return -EIO;
	ret = irq_set_irqchip_state(irq, IRQCHIP_STATE_PENDING, true);
	if (ret)
		return ret;
	ret = readl_poll_timeout(data, after, !(after & VM_LATCH), 10, 200000);
	if (ret)
		return ret;
	synchronize_irq(irq);
	if (after != (before & ~VM_LATCH)) {
		pr_err("gerda-gpio-test: unexpected bank change %#x -> %#x\n", before, after);
		return -EIO;
	}
	if (irq_get_irqchip_state(irq, IRQCHIP_STATE_MASKED, &masked) || !masked) {
		pr_err("gerda-gpio-test: backup release left the GIC interrupt unmasked\n");
		return -EIO;
	}
	ret = irq_set_irqchip_state(irq, IRQCHIP_STATE_PENDING, true);
	if (ret)
		return ret;
	ret = irq_get_irqchip_state(irq, IRQCHIP_STATE_PENDING, &pending);
	if (irq_set_irqchip_state(irq, IRQCHIP_STATE_PENDING, false) ||
	    ret || !pending || readl(data) != after)
		return -EIO;
	return 0;
}

static int __init gpio_irq_test_init(void)
{
	struct device_node *node;
	struct platform_device *pdev;
	struct resource *res, *mux;
	struct irq_data *desc;
	void __iomem *bank;
	int irq, ret = -ENODEV;

	if (!of_machine_is_compatible("arm,vexpress,v2p-ca9") ||
	    !of_machine_is_compatible("panasonic,gerdac-hwe"))
		return -ENODEV;
	node = of_find_node_by_path("/gpio@48003000");
	if (!node)
		return -ENODEV;
	pdev = of_device_is_compatible(node, "pioneer,gerda-gpio-vm") ?
		of_find_device_by_node(node) : NULL;
	of_node_put(node);
	if (!pdev)
		return -ENODEV;
	device_lock(&pdev->dev);
	res = platform_get_resource(pdev, IORESOURCE_MEM, 0);
	mux = platform_get_resource(pdev, IORESOURCE_MEM, 1);
	if (!pdev->dev.driver || strcmp(pdev->dev.driver->name, "gerdac-gpio") ||
	    !res || res->start != VM_BANK || resource_size(res) != 0xa0 ||
	    !mux || mux->start != VM_BANK + 0x108 || resource_size(mux) != 4)
		goto out;
	irq = platform_get_irq(pdev, 0);
	if (irq <= 0)
		goto out;
	desc = irq_get_irq_data(irq);
	if (!desc || irqd_to_hwirq(desc) != VM_IRQ ||
	    irqd_get_trigger_type(desc) != IRQ_TYPE_EDGE_RISING)
		goto out;
	bank = ioremap(VM_BANK, 0x10c);
	if (!bank) {
		ret = -ENOMEM;
		goto out;
	}
	ret = check_irq(irq, bank);
	iounmap(bank);
out:
	device_unlock(&pdev->dev);
	put_device(&pdev->dev);
	return ret;
}

static void __exit gpio_irq_test_exit(void)
{
}

module_init(gpio_irq_test_init);
module_exit(gpio_irq_test_exit);
MODULE_DESCRIPTION("Gerda GPIO backup interrupt test on VExpress SRAM");
MODULE_LICENSE("GPL");
