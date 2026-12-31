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

/* The boot command selects mtdblock1 by ordinal. A valid magic word in
 * the aperture alone says nothing about partition order or boundaries.
 * The upper three controller resources are checked but never mapped.
 */
static bool mn_nor_layout(struct platform_device *pdev)
{
	static const struct {
		u32 base, size;
	} windows[] = {
		{ 0x40000000, SZ_64M }, { 0x9c041000, SZ_4K },
		{ 0x9c040a00, 0x200 }, { 0x9c040000, 0x200 },
	};
	static const struct {
		const char *label;
		u32 offset, size;
	} parts[] = {
		{ "kernel", 0, 0xb90000 },
		{ "rootfs", 0xb90000, 0x1400000 },
		{ "data", 0x2010000, 0x1ae0000 },
		{ "log", 0x3af0000, 0x100000 },
		{ "RWtest", 0x3bf0000, 0x8000 },
		{ "header", 0x3bf8000, 0x8000 },
		{ "image", 0x3c00000, 0x400000 },
	};
	struct device_node *np = pdev->dev.of_node;
	const char *type;
	unsigned int i;
	u32 n;

	if (of_property_read_string(np, "type", &type) || strcmp(type, "mx66l51235f") ||
	    of_property_read_u32(np, "num-cs", &n) || n != 2 ||
	    of_property_read_u32(np, "#address-cells", &n) || n != 1 ||
	    of_property_read_u32(np, "#size-cells", &n) || n != 1 ||
	    of_property_count_u32_elems(np, "reg") != 2 * ARRAY_SIZE(windows))
		return false;
	for (i = 0; i < ARRAY_SIZE(windows); i++) {
		struct resource *res = platform_get_resource(pdev, IORESOURCE_MEM, i);

		if (!res || res->start != windows[i].base || resource_size(res) != windows[i].size)
			return false;
	}
	i = 0;
	for_each_child_of_node_scoped(np, part) {
		const char *label;
		u32 reg[2];

		if (i == ARRAY_SIZE(parts) || !of_node_name_eq(part, "partition") ||
		    !of_device_is_available(part) || of_property_present(part, "compatible") ||
		    of_property_read_string(part, "label", &label) || strcmp(label, parts[i].label) ||
		    of_property_count_u32_elems(part, "reg") != ARRAY_SIZE(reg) ||
		    of_property_read_u32_array(part, "reg", reg, ARRAY_SIZE(reg)) ||
		    reg[0] != parts[i].offset || reg[1] != parts[i].size)
			return false;
		i++;
	}
	return i == ARRAY_SIZE(parts);
}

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

/* Image+0x240d18 uses the mx66l51235f table to publish this geometry
 * for the 64 MiB aperture. These are metadata only. Keep the ROM flags
 * and leave the write and erase operations absent.
 */
static noinline void mn_nor_geometry(struct mtd_info *mtd, resource_size_t size)
{
	mtd->type = MTD_ROM;
	mtd->flags = MTD_CAP_ROM | MTD_NO_ERASE;
	mtd->size = size;
	mtd->erasesize = SZ_4K;
	mtd->writesize = 1;
	mtd->writebufsize = 256;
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
	if (!mn_nor_layout(pdev))
		return dev_err_probe(dev, -EINVAL, "unexpected Gerda NOR layout\n");
	res = platform_get_resource(pdev, IORESOURCE_MEM, 0);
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
	mn_nor_geometry(mtd, resource_size(res));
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
