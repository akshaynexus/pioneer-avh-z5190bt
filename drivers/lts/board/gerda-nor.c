// SPDX-License-Identifier: GPL-2.0-only
/* The stock NOR driver reads via aperture zero. No write or erase cycles. */
#include <linux/io.h>
#include <linux/magic.h>
#include <linux/mtd/mtd.h>
#include <linux/of.h>
#include <linux/platform_device.h>
#include <linux/sizes.h>

struct mn_nor {
	struct mtd_info mtd;
	void __iomem *window;
};

static int mn_read(struct mtd_info *mtd, loff_t from, size_t len,
		   size_t *retlen, u_char *buf)
{
	struct mn_nor *nor = container_of(mtd, struct mn_nor, mtd);

	*retlen = 0;
	if (from < 0 || from > mtd->size || len > mtd->size - from)
		return -EINVAL;
	memcpy_fromio(buf, nor->window + (size_t)from, len);
	*retlen = len;
	return 0;
}

static int mn_nor_probe(struct platform_device *pdev)
{
	static const char * const parsers[] = { "ofpart", NULL };
	struct device *dev = &pdev->dev;
	struct resource *res;
	struct mn_nor *nor;
	struct mtd_info *mtd;

	if (!of_machine_is_compatible("panasonic,gerdac-hwe"))
		return -ENODEV;
	res = platform_get_resource(pdev, IORESOURCE_MEM, 0);
	if (!res || res->start != 0x40000000 || resource_size(res) != SZ_64M)
		return -EINVAL;
	nor = devm_kzalloc(dev, sizeof(*nor), GFP_KERNEL);
	if (!nor)
		return -ENOMEM;
	nor->window = devm_ioremap_resource(dev, res);
	if (IS_ERR(nor->window))
		return PTR_ERR(nor->window);

	/* Require a preconfigured aperture and the pinned rootfs geometry. */
	if (readl(nor->window + 0xb90000) != SQUASHFS_MAGIC)
		return dev_err_probe(dev, -ENODEV, "no mapped Gerda rootfs\n");

	mtd = &nor->mtd;
	mtd->name = "gerda-rom";
	mtd->dev.parent = dev;
	mtd_set_of_node(mtd, dev->of_node);
	mtd->type = MTD_ROM;
	mtd->flags = MTD_CAP_ROM | MTD_NO_ERASE;
	mtd->size = resource_size(res);
	mtd->erasesize = 1; /* Logical read granularity only. */
	mtd->writesize = 1;
	mtd->writebufsize = 1;
	mtd->_read = mn_read;
	return mtd_device_parse_register(mtd, parsers, NULL, NULL, 0);
}

static const struct of_device_id mn_nor_match[] = {
	{ .compatible = "panasonic,mn-nor" },
	{}
};

/* Root storage is a fixed, built-in device and must never be hot-unbound. */
static struct platform_driver mn_nor = {
	.driver = {
		.name = "gerda-rom",
		.of_match_table = mn_nor_match,
		.suppress_bind_attrs = true,
	},
	.probe = mn_nor_probe,
};
builtin_platform_driver(mn_nor);
