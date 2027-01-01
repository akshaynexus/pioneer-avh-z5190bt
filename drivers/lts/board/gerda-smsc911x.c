// SPDX-License-Identifier: GPL-2.0-only
/*
 * The 8.11 ARM Image registers smsc911x.0 outside the DT and reaches the chip
 * through the bridge operations in smsc911x-gerda.h. Keep this descriptor
 * intact for comparison against the platform init at +0x595564. A physical
 * board needs the "panasonic,gerdac-smsc911x" node, which the pinned tree
 * leaves disabled; the register window lies inside the NOR controller's page.
 */
#include <linux/of.h>
#include <linux/platform_device.h>
#include <linux/property.h>
#include <linux/sizes.h>
#include <linux/smsc911x.h>

static const struct resource gerda_smsc_resources[] = {
	DEFINE_RES_MEM_NAMED(0x9c041804, 0x14d, "smsc911x-memory"),
	DEFINE_RES_IRQ(124),
};

static const struct smsc911x_platform_config gerda_smsc_config = {
	.irq_polarity = SMSC911X_IRQ_POLARITY_ACTIVE_HIGH,
	.irq_type = SMSC911X_IRQ_TYPE_PUSH_PULL,
	.flags = SMSC911X_USE_16BIT,
	.phy_interface = PHY_INTERFACE_MODE_NA,
};

/* 6.18's smsc911x_probe_config() falls back to platform data only for
 * -ENXIO. A missing firmware node returns -EINVAL, selecting open-drain,
 * active-low defaults. Supply the same bus and IRQ settings explicitly.
 */
static const struct property_entry gerda_smsc_properties[] = {
	PROPERTY_ENTRY_U32("reg-io-width", 2),
	PROPERTY_ENTRY_BOOL("smsc,irq-active-high"),
	PROPERTY_ENTRY_BOOL("smsc,irq-push-pull"),
	{},
};

static const struct property_entry gerda_smsc_bridge_properties[] = {
	PROPERTY_ENTRY_U32("reg-io-width", 2),
	PROPERTY_ENTRY_BOOL("smsc,irq-active-high"),
	PROPERTY_ENTRY_BOOL("smsc,irq-push-pull"),
	PROPERTY_ENTRY_BOOL("panasonic,gerda-bridge"),
	{},
};

static const struct platform_device_info gerda_smsc_device __used = {
	.name = "smsc911x",
	.id = 0,
	.res = gerda_smsc_resources,
	.num_res = ARRAY_SIZE(gerda_smsc_resources),
	.data = &gerda_smsc_config,
	.size_data = sizeof(gerda_smsc_config),
	.properties = gerda_smsc_properties,
};

/* Permit only the VExpress A9 LAN9118 fixture, with a Linux-mapped IRQ.
 * The stock resource length includes the last byte at offset 0x14c.
 */
static noinline int gerda_smsc_translate(struct resource *res,
					 const struct resource *vm, int irq)
{
	if (!vm || vm->start != 0x4e000000 || resource_size(vm) != SZ_64K ||
	    resource_type(vm) != IORESOURCE_MEM || irq <= 0)
		return -EINVAL;
	res[0] = gerda_smsc_resources[0];
	resource_set_range(&res[0], vm->start, resource_size(&gerda_smsc_resources[0]));
	res[1] = DEFINE_RES_IRQ(irq);
	return 0;
}

static int gerda_smsc_probe(struct platform_device *pdev)
{
	/* The reused OF node takes priority over the software properties.
	 * Keep the node's supplies, but reject settings which could replace
	 * the 8.11 bus, PHY or MAC configuration in smsc911x_probe_config().
	 */
	static const char * const overrides[] = {
		"reg-io-width", "reg-shift", "phy-mode", "phy-connection-type",
		"smsc,force-internal-phy", "smsc,force-external-phy",
		"smsc,save-mac-address", "mac-address", "local-mac-address",
		"address", "nvmem-cells",
	};
	struct platform_device_info info = gerda_smsc_device;
	struct resource res[ARRAY_SIZE(gerda_smsc_resources)];
	struct platform_device *child;
	struct resource *mem;
	unsigned int i;
	int irq, ret;
	bool vm;

	vm = of_device_is_compatible(pdev->dev.of_node, "pioneer,gerda-smsc911x-vm");
	if (!of_machine_is_compatible("panasonic,gerdac-hwe") ||
	    of_machine_is_compatible("arm,vexpress,v2p-ca9") != vm)
		return -ENODEV;

	irq = platform_get_irq(pdev, 0);
	if (irq < 0)
		return irq;
	mem = platform_get_resource(pdev, IORESOURCE_MEM, 0);
	if (vm) {
		ret = gerda_smsc_translate(res, mem, irq);
		if (ret)
			return ret;
	} else {
		if (!mem || mem->start != gerda_smsc_resources[0].start ||
		    resource_size(mem) != resource_size(&gerda_smsc_resources[0]))
			return dev_err_probe(&pdev->dev, -EINVAL,
					     "unexpected Gerda SMSC window\n");
		res[0] = gerda_smsc_resources[0];
		res[1] = DEFINE_RES_IRQ(irq);
		info.properties = gerda_smsc_bridge_properties;
	}
	for (i = 0; i < ARRAY_SIZE(overrides); i++)
		if (of_property_present(pdev->dev.of_node, overrides[i]))
			return dev_err_probe(&pdev->dev, -EINVAL,
					     "unexpected SMSC override %s\n", overrides[i]);

	/* Retain the VExpress power-supply references. Mark the node as
	 * reused so the child matches smsc911x by name, never this driver.
	 */
	info.parent = &pdev->dev;
	info.fwnode = dev_fwnode(&pdev->dev);
	info.of_node_reused = true;
	info.res = res;
	child = platform_device_register_full(&info);
	if (IS_ERR(child))
		return PTR_ERR(child);
	platform_set_drvdata(pdev, child);
	return 0;
}

static void gerda_smsc_remove(struct platform_device *pdev)
{
	platform_device_unregister(platform_get_drvdata(pdev));
}

static const struct of_device_id gerda_smsc_match[] = {
	{ .compatible = "panasonic,gerdac-smsc911x" },
	{ .compatible = "pioneer,gerda-smsc911x-vm" },
	{}
};

static struct platform_driver gerda_smsc = {
	.driver = {
		.name = "gerda-smsc911x",
		.of_match_table = gerda_smsc_match,
	},
	.probe = gerda_smsc_probe,
	.remove = gerda_smsc_remove,
};
builtin_platform_driver(gerda_smsc);
