// SPDX-License-Identifier: GPL-2.0-only
/*
 * Gerda-C EHCI ports. Included by ehci-hcd.c, as the 8.11 driver was: its
 * funcmng inserts ehci-hcd.ko by file name and removes ehci_hcd to hand the
 * port to a device controller, so the glue must share that module.
 *
 * Nothing binds without an enabled panasonic,gerda-ehci node on the
 * physical board. Elsewhere this remains the plain upstream library.
 */
#include <linux/gerda-controls.h>
#include <linux/irq.h>
#include <linux/of.h>
#include <linux/platform_device.h>
#include <asm/outercache.h>

/* host_res at .rodata+0x158. Hardware IRQ IDs, equal to the legacy numbers. */
static const struct pan_ehci_board {
	u32 base, hwirq;
} pan_ehci_boards[] = {
	{ 0x9c00a000, 159 },
	{ 0x9c03a000, 164 },
};
#define PAN_EHCI_SIZE	0x200
#define PAN_EHCI_CAPS	0x100
/* Written after ehci_setup, relative to the operational registers. */
#define PAN_EHCI_BURST	0x20
#define PAN_EHCI_FIFO	0x24

static bool pan_ehci_active;

static noinline int pan_ehci_setup(struct usb_hcd *hcd)
{
	struct ehci_hcd *ehci = hcd_to_ehci(hcd);
	void __iomem *regs;
	int ret;

	hcd->has_tt = 1;
	ehci->caps = hcd->regs + PAN_EHCI_CAPS;
	ret = ehci_setup(hcd);
	if (ret)
		return ret;
	regs = ehci->regs;
	writel(0x1010, regs + PAN_EHCI_BURST);
	writel(0x80000, regs + PAN_EHCI_FIFO);
	return 0;
}

/* 8.11 has no bus suspend or resume callbacks, and funcmng controls port
 * power itself. Leave them out so an idle root hub is never suspended.
 */
static const struct hc_driver pan_ehci_hc_driver = {
	.description		= hcd_name,
	.product_desc		= "panasonic EHCI Host Controller",
	.hcd_priv_size		= sizeof(struct ehci_hcd),
	.irq			= ehci_irq,
	.flags			= HCD_USB2 | HCD_DMA | HCD_MEMORY | HCD_BH,
	.reset			= pan_ehci_setup,
	.start			= ehci_run,
	.stop			= ehci_stop,
	.shutdown		= ehci_shutdown,
	.urb_enqueue		= ehci_urb_enqueue,
	.urb_dequeue		= ehci_urb_dequeue,
	.endpoint_disable	= ehci_endpoint_disable,
	.endpoint_reset		= ehci_endpoint_reset,
	.get_frame_number	= ehci_get_frame,
	.hub_status_data	= ehci_hub_status_data,
	.hub_control		= ehci_hub_control,
	.relinquish_port	= ehci_relinquish_port,
	.port_handed_over	= ehci_port_handed_over,
	.clear_tt_buffer_complete = ehci_clear_tt_buffer_complete,
	.free_dev		= ehci_remove_device,
};

static int pan_ehci_probe(struct platform_device *pdev)
{
	struct device *dev = &pdev->dev;
	struct irq_data *data;
	struct resource *res;
	struct usb_hcd *hcd;
	unsigned int port;
	int irq, ret;

	if (usb_disabled() || !pan_ehci_active)
		return -ENODEV;
	/* CPU 0 always enables the shared L2. Schedules and payloads would be
	 * stale on the bus without its maintenance operations.
	 */
	if (!outer_cache.sync)
		return dev_err_probe(dev, -ENODEV, "L2 maintenance is not attached\n");
	res = platform_get_resource(pdev, IORESOURCE_MEM, 0);
	if (!res)
		return -EINVAL;
	for (port = 0; port < ARRAY_SIZE(pan_ehci_boards); port++)
		if (res->start == pan_ehci_boards[port].base)
			break;
	if (port == ARRAY_SIZE(pan_ehci_boards) || resource_size(res) != PAN_EHCI_SIZE)
		return dev_err_probe(dev, -EINVAL, "unexpected EHCI registers\n");
	irq = platform_get_irq(pdev, 0);
	if (irq < 0)
		return irq;
	data = irq_get_irq_data(irq);
	if (!data || irqd_to_hwirq(data) != pan_ehci_boards[port].hwirq ||
	    irqd_get_trigger_type(data) != IRQ_TYPE_LEVEL_HIGH)
		return dev_err_probe(dev, -EINVAL, "unexpected EHCI interrupt\n");
	ret = dma_coerce_mask_and_coherent(dev, DMA_BIT_MASK(32));
	if (ret)
		return ret;

	gerda_host_pins(port);
	hcd = usb_create_hcd(&pan_ehci_hc_driver, dev, dev_name(dev));
	if (!hcd)
		return -ENOMEM;
	hcd->regs = devm_ioremap_resource(dev, res);
	if (IS_ERR(hcd->regs)) {
		ret = PTR_ERR(hcd->regs);
		goto put;
	}
	hcd->rsrc_start = res->start;
	hcd->rsrc_len = resource_size(res);
	ret = usb_add_hcd(hcd, irq, IRQF_SHARED);
	if (ret)
		goto put;
	return 0;
put:
	usb_put_hcd(hcd);
	return ret;
}

static void pan_ehci_remove(struct platform_device *pdev)
{
	struct usb_hcd *hcd = platform_get_drvdata(pdev);

	usb_remove_hcd(hcd);
	usb_put_hcd(hcd);
}

static const struct of_device_id pan_ehci_match[] = {
	{ .compatible = "panasonic,gerda-ehci" }, {}
};

static struct platform_driver pan_ehci_driver = {
	.probe = pan_ehci_probe,
	.remove = pan_ehci_remove,
	.shutdown = usb_hcd_platform_shutdown,
	.driver = {
		.name = "panasonic-ehci",
		.of_match_table = pan_ehci_match,
		.suppress_bind_attrs = true,
	},
};

/* As in 8.11, one power-up covers both ports for the life of the module. */
static int __init pan_ehci_start(void)
{
	struct device_node *np;
	int ret;

	if (!of_machine_is_compatible("panasonic,gerdac-hwe") ||
	    of_machine_is_compatible("arm,vexpress"))
		return 0;
	for_each_compatible_node(np, NULL, "panasonic,gerda-ehci")
		if (of_device_is_available(np))
			break;
	if (!np)
		return 0;
	of_node_put(np);
	ret = gerda_host_get();
	if (ret)
		return ret;
	pan_ehci_active = true;
	ret = platform_driver_register(&pan_ehci_driver);
	if (ret) {
		pan_ehci_active = false;
		gerda_host_put();
	}
	return ret;
}

static void pan_ehci_stop(void)
{
	if (!pan_ehci_active)
		return;
	platform_driver_unregister(&pan_ehci_driver);
	pan_ehci_active = false;
	gerda_host_put();
}
