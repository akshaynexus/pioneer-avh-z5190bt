// SPDX-License-Identifier: GPL-2.0-only
/* Gerda only. DT resources and an explicit module option are both required.
 * The two ports share board registers. Claim them before the first access.
 */
#include <linux/completion.h>
#include <linux/delay.h>
#include <linux/gerda-controls.h>
#include <linux/io.h>
#include <linux/irq.h>
#include <linux/module.h>
#include <linux/of.h>
#include <linux/platform_device.h>
#include <linux/unaligned.h>
#include <linux/workqueue.h>
#include "panasonic.h"
#include "panasonic_seq.h"

static bool physical;
module_param(physical, bool, 0444);
MODULE_PARM_DESC(physical, "Register the Gerda DT controller driver (PIO only)");

struct pan_hw {
	struct pan_dev dev;
	struct pan_io io;
	struct usb_gadget_ops ops;
	struct completion released;
	struct work_struct kick;
	void __iomem *base[PAN_SYS]; /* The two port-local banks, UDC and PHY. */
	unsigned int port;
	bool callbacks;
};

static u32 bank_read(void *ctx, enum pan_bank bank, unsigned int reg)
{
	struct pan_hw *hw = ctx;

	return readl(hw->base[bank] + reg);
}

static void bank_write(void *ctx, enum pan_bank bank, unsigned int reg, u32 value)
{
	struct pan_hw *hw = ctx;

	writel(value, hw->base[bank] + reg);
}

static u32 controller_read(void *ctx, unsigned int reg)
{
	return bank_read(ctx, PAN_UDC, reg);
}

static void controller_write(void *ctx, unsigned int reg, u32 value)
{
	bank_write(ctx, PAN_UDC, reg, value);
}

/* Use the same 32-bit stores of little-endian pairs as the stock PIO
 * tail. Do not borrow the shared copy engine or derive DMA addresses
 * from kernel pointers as 8.11 does for the aligned part.
 */
static int fifo_push(void *ctx, unsigned int fifo, const u8 *data, unsigned int len)
{
	unsigned int i;

	for (i = 0; i < len; i += 2)
		controller_write(ctx, fifo, get_unaligned_le16(data + i));
	return len;
}

static void prime(struct work_struct *work)
{
	struct pan_hw *hw = container_of(work, struct pan_hw, kick);

	pan_service_ready(&hw->dev);
}

static void schedule_prime(void *ctx)
{
	struct pan_hw *hw = ctx;

	if (hw->callbacks)
		schedule_work(&hw->kick);
}

static int pullup(struct usb_gadget *g, int on)
{
	struct pan_hw *hw = container_of(g, struct pan_hw, dev.gadget);
	unsigned long flags;

	spin_lock_irqsave(&hw->dev.lock, flags);
	/* EHCI sets bit 0 of this PHY word when its module loads. */
	spin_lock(&gerda_phy_lock);
	pan_link(&hw->io, on);
	spin_unlock(&gerda_phy_lock);
	spin_unlock_irqrestore(&hw->dev.lock, flags);
	return 0;
}

/* The UDC core disables callbacks before unbinding the functions.
 * Synchronize both sources of givebacks before requests can be freed.
 */
static void async_callbacks(struct usb_gadget *g, bool enable)
{
	struct pan_hw *hw = container_of(g, struct pan_hw, dev.gadget);
	unsigned long flags;

	spin_lock_irqsave(&hw->dev.lock, flags);
	if (hw->callbacks == enable) {
		spin_unlock_irqrestore(&hw->dev.lock, flags);
		return;
	}
	hw->callbacks = enable;
	spin_unlock_irqrestore(&hw->dev.lock, flags);
	if (enable) {
		enable_irq(g->irq);
	} else {
		disable_irq(g->irq);
		cancel_work_sync(&hw->kick);
	}
}

static void gadget_release(struct device *dev)
{
	struct pan_hw *hw = container_of(dev_to_usb_gadget(dev), struct pan_hw, dev.gadget);

	complete(&hw->released);
}

static int map_resources(struct platform_device *pdev, struct pan_hw *hw)
{
	static const struct resource board[] = {
		DEFINE_RES_MEM(0x9c010000, 0x100),
		DEFINE_RES_MEM(0x9c011010, 0x20),
		DEFINE_RES_MEM(0x9c000000, 0x20),
	};
	struct resource *res;
	const struct resource *expected;
	struct irq_data *data;
	unsigned int port, i;
	int irq;

	res = platform_get_resource(pdev, IORESOURCE_MEM, 0);
	if (!res)
		return -EINVAL;
	port = res->start == pan_resources[1][0].start;
	for (i = 0; i < PAN_BANKS; i++) {
		expected = i < PAN_SYS ? &pan_resources[port][i] : &board[i - PAN_SYS];
		res = platform_get_resource(pdev, IORESOURCE_MEM, i);
		if (!res || res->start != expected->start || res->end != expected->end)
			return -EINVAL;
		if (i >= PAN_SYS)
			continue; /* Gerda controls owns the shared words. */
		hw->base[i] = devm_ioremap_resource(&pdev->dev, res);
		if (IS_ERR(hw->base[i]))
			return PTR_ERR(hw->base[i]);
	}
	irq = platform_get_irq(pdev, 0);
	if (irq < 0)
		return irq;
	data = irq_get_irq_data(irq);
	if (!data || irqd_to_hwirq(data) != pan_resources[port][3].start ||
	    irqd_get_trigger_type(data) != IRQ_TYPE_LEVEL_HIGH)
		return -EINVAL;
	hw->dev.gadget.irq = irq;
	hw->port = port;
	return 0;
}

static int pan_probe(struct platform_device *pdev)
{
	struct device *parent = &pdev->dev;
	struct usb_gadget *g;
	struct pan_hw *hw;
	int rc;

	if (!of_device_is_compatible(parent->of_node, "panasonic,gerda-udc") ||
	    !of_device_is_available(parent->of_node))
		return -ENODEV;
	hw = devm_kzalloc(parent, sizeof(*hw), GFP_KERNEL);
	if (!hw)
		return -ENOMEM;
	rc = map_resources(pdev, hw);
	if (rc)
		return dev_err_probe(parent, rc, "invalid or unavailable UDC resources\n");
	g = &hw->dev.gadget;
	rc = devm_request_irq(parent, g->irq, pan_irq, IRQF_NO_AUTOEN,
			      dev_name(parent), &hw->dev);
	if (rc)
		return dev_err_probe(parent, rc, "cannot reserve UDC interrupt\n");

	init_completion(&hw->released);
	INIT_WORK(&hw->kick, prime);
	hw->io = (struct pan_io){ hw, bank_read, bank_write };
	rc = gerda_usb_get(hw->port);
	if (rc)
		return dev_err_probe(parent, rc, "cannot claim shared USB controls\n");
	/* .text+0x1f6c loads 0x0ffffe38, 1000 * 268435 at HZ=250. */
	usleep_range(1000, 1500);
	controller_write(hw, P_INTR, 0);
	spin_lock_irq(&gerda_phy_lock);
	pan_link(&hw->io, 0);
	spin_unlock_irq(&gerda_phy_lock);
	rc = pan_init(&hw->dev, (struct pan_bus){
		.ctx = hw, .read = controller_read, .write = controller_write,
		.push_aligned = fifo_push, .kick = schedule_prime,
	}, NULL);
	controller_write(hw, P_INTR, 0);
	if (rc)
		goto off;

	/* EP8 has no serviceable interrupt in the 8.11 handler. */
	list_del_init(&hw->dev.eps[8].ep.ep_list);
	hw->ops = *g->ops;
	hw->ops.udc_start = pan_start;
	hw->ops.udc_stop = pan_stop;
	hw->ops.udc_async_callbacks = async_callbacks;
	hw->ops.pullup = pullup;
	g->ops = &hw->ops;
	g->name = "panasonic_udc";
	g->is_selfpowered = true;
	platform_set_drvdata(pdev, hw);
	rc = usb_add_gadget_udc_release(parent, g, gadget_release);
	if (!rc)
		return 0;
	wait_for_completion(&hw->released);
off:
	gerda_usb_put(hw->port);
	return rc;
}

static void pan_remove(struct platform_device *pdev)
{
	struct pan_hw *hw = platform_get_drvdata(pdev);

	usb_del_gadget_udc(&hw->dev.gadget);
	wait_for_completion(&hw->released);
	gerda_usb_put(hw->port);
}

static const struct of_device_id pan_match[] = {
	{ .compatible = "panasonic,gerda-udc" }, {}
};
MODULE_DEVICE_TABLE(of, pan_match);

static struct platform_driver pan_driver = {
	.probe = pan_probe,
	.remove = pan_remove,
	.driver = { .name = "panasonic_udc", .of_match_table = pan_match },
};

#ifdef AVH_PAN_LAB
static bool vm;
module_param(vm, bool, 0444);
MODULE_PARM_DESC(vm, "Enable the VExpress differential tests and RAM bus");
#endif

static int __init pan_register(void)
{
#ifdef AVH_PAN_LAB
	if (vm)
		return physical ? -EINVAL : pan_lab_init();
#endif
	if (!physical || !of_machine_is_compatible("panasonic,gerdac-hwe") ||
	    of_machine_is_compatible("arm,vexpress"))
		return -ENODEV;
	return platform_driver_register(&pan_driver);
}

static void __exit pan_unregister(void)
{
#ifdef AVH_PAN_LAB
	if (vm) {
		pan_lab_exit();
		return;
	}
#endif
	platform_driver_unregister(&pan_driver);
}

module_init(pan_register);
module_exit(pan_unregister);
MODULE_LICENSE("GPL");
MODULE_DESCRIPTION("AVH 8.11 Panasonic UDC for Gerda");
