// SPDX-License-Identifier: GPL-2.0-only
/*
 * Gerda-C MN SPI NOR. Reads go through memory aperture zero. Program and
 * erase follow the 8.11 mn_nor_write/mn_nor_erase register order and are
 * offered only with gerda_nor.writable=1, or above the root filesystem with
 * gerda_nor.data_writable=1, because this flash also holds the boot image
 * and the mounted root.
 */
#include <linux/delay.h>
#include <linux/io.h>
#include <linux/iopoll.h>
#include <linux/gerda-policy.h>
#include <linux/magic.h>
#include <linux/module.h>
#include <linux/mtd/mtd.h>
#include <linux/mutex.h>
#include <linux/of.h>
#include <linux/platform_device.h>
#include <linux/sizes.h>
#include <linux/unaligned.h>

/* Controller bank, selected by chip-select count: (num-cs >> 1) * 0x200. */
#define NOR_ERASE_CHIP		0x014
#define NOR_ERASE_SECTOR	0x01c
#define NOR_ERASE_ADDR		0x024
#define NOR_MODE		0x030
#define NOR_CLOCK		0x034
#define NOR_RC			0x038
#define NOR_SECMD		0x048
#define NOR_STATUS		0x050
#define NOR_SECMD_4B		0x070
#define NOR_OPCODE		0x09c
#define NOR_ADDR_MODE		0x0f0
#define NOR_AT			0x100
#define NOR_ID_CTRL		0x104
#define NOR_ID_ADDR		0x108
#define NOR_ID_CMD		0x10c
#define NOR_ID_DATA		0x120
#define NOR_ID_CS		0x128
#define NOR_PROG_MODE		0x130
#define NOR_ID_ENABLE		0x148
#define NOR_ID_START		0x14c
#define NOR_ID_BUSY		BIT(4)
/* Program window, resource two. */
#define NOR_PROG_COUNT		0x000
#define NOR_PROG_ADDR		0x008
#define NOR_PROG_START		0x00c
#define NOR_PROG_DATA		0x100

#define NOR_DATA_START		0x2010000	/* end of rootfs */
#define NOR_JEDEC		0xc2201a	/* mx66l51235f */
#define NOR_HEADER_MAGIC	0xa55a5aa5
#define NOR_HEADER_DEBUG	0x7000
#define NOR_HEADER_USB_HUB	0x6000

/* Port limits, not flash timing specifications. */
#define NOR_FAST_POLLS		8
#define NOR_POLL_US		50
#define NOR_TIMEOUT_US		USEC_PER_SEC

static bool writable;
module_param(writable, bool, 0444);
MODULE_PARM_DESC(writable, "Enable program and erase of the boot flash");

/* funcmng and the Bluetooth service keep settings, pairings, logs and the
 * splash image in partitions two to six. The kernel and root come first and
 * hold everything needed for the next boot, so they stay protected here.
 */
static bool data_writable;
module_param(data_writable, bool, 0444);
MODULE_PARM_DESC(data_writable, "Enable program and erase above the kernel and rootfs partitions");

static bool force_console;
module_param(force_console, bool, 0444);
MODULE_PARM_DESC(force_console, "Keep ttyS0 kernel console enabled regardless of NOR header flag");

struct gerda_nor_hw {
	void __iomem *regs;	/* resource one */
	void __iomem *prog;	/* resource two */
	u32 cs;
	u32 mult;
	u32 phys;		/* aperture bus address used for programming */
	void __iomem *pending;	/* timed-out operation, protected by mn_nor.lock */
};

struct mn_nor {
	struct mtd_info mtd;
	void __iomem *window;
	struct mutex lock;
	struct gerda_nor_hw hw;
	bool debug_serial;
	bool usb_hub;
};

static void __iomem *gerda_nor_bank(struct gerda_nor_hw *hw)
{
	return hw->regs + (hw->cs >> 1) * 0x200;
}

static noinline int gerda_nor_wait(void __iomem *reg, u32 mask, u32 want)
{
	unsigned int spins;
	u32 value;

	/* Keep short transactions cheap. Sleep on long ones instead of
	 * burning a million register reads at a CPU-dependent rate.
	 */
	for (spins = 0; spins < NOR_FAST_POLLS; spins++) {
		if ((readl(reg) & mask) == want)
			return 0;
		cpu_relax();
	}
	return readl_poll_timeout(reg, value, (value & mask) == want,
				  NOR_POLL_US, NOR_TIMEOUT_US);
}

/*
 * Image+0x240f58..0x241144: manual RDID. The stock probe clocks five bytes,
 * mult bytes per data-register read, and compares bytes 0, mult and 2*mult.
 */
static noinline int gerda_nor_read_id(struct gerda_nor_hw *hw, u32 *jedec)
{
	void __iomem *bank = gerda_nor_bank(hw);
	u32 mult = hw->mult, total = 5 * mult, n, i;
	u8 id[10];
	int ret;

	if (!mult || mult > sizeof(id) / 5)
		return -EINVAL;
	writel(1, bank + NOR_ID_ENABLE);
	ret = gerda_nor_wait(bank + NOR_ID_ENABLE, NOR_ID_BUSY, NOR_ID_BUSY);
	if (ret)
		goto out;
	writel(0x81, bank + NOR_ID_CTRL);
	writel(0x9f, bank + NOR_ID_CMD);
	writel(hw->cs & 1, bank + NOR_ID_CS);
	writel(1, bank + NOR_ID_START);
	ret = gerda_nor_wait(bank + NOR_ID_START, NOR_ID_BUSY, 0);
	if (ret)
		goto out;
	writel(0, bank + NOR_ID_CMD);
	writel(0, bank + NOR_ID_ADDR);
	for (n = 0; n < total; n += mult) {
		u32 word;

		writel(n == total - mult ? 0x8 : 0x88, bank + NOR_ID_CTRL);
		writel(1, bank + NOR_ID_START);
		ret = gerda_nor_wait(bank + NOR_ID_START, NOR_ID_BUSY, 0);
		if (ret)
			goto out;
		word = readl(bank + NOR_ID_DATA);
		for (i = 0; i < mult; i++)
			id[n + i] = word >> (8 * i);
	}
	*jedec = id[0] << 16 | id[mult] << 8 | id[2 * mult];
out:
	writel(0, bank + NOR_ID_ENABLE);
	return ret;
}

/* Controller setup performed by the 8.11 probe before it registers the MTD. */
static noinline __used int gerda_nor_setup(struct gerda_nor_hw *hw)
{
	void __iomem *bank = gerda_nor_bank(hw);
	bool changed = false;
	u32 jedec = 0;
	int ret;

	hw->mult = readl(bank + NOR_MODE);
	/* Only one device per select fits the pinned 64 MiB aperture. */
	if (hw->mult != 1)
		return -ENODEV;
	ret = gerda_nor_read_id(hw, &jedec);
	if (ret)
		return ret;
	if (jedec != NOR_JEDEC)
		return -ENODEV;
	if (readl(bank + NOR_SECMD) != 0x20) {
		writel(0x20, bank + NOR_SECMD);
		changed = true;
	}
	if (readl(bank + NOR_SECMD_4B) != 0x21) {
		writel(0x21, bank + NOR_SECMD_4B);
		changed = true;
	}
	/* Image+0x240f4c skips the latch when both opcodes were current. */
	if (changed)
		writel(1, bank + NOR_ADDR_MODE);
	/* Logged by the stock driver as clk, rc and at. */
	readl(bank + NOR_CLOCK);
	readl(bank + NOR_RC);
	readl(bank + NOR_AT);
	return 0;
}

static void gerda_nor_write_disable(struct gerda_nor_hw *hw)
{
	void __iomem *bank = gerda_nor_bank(hw);

	writel(4, bank + NOR_OPCODE);
	writel(1, bank + NOR_ADDR_MODE);
}

/* Stock only sends write-disable after completion. A timeout reports
 * the failure to MTD but cannot cancel a controller transaction. Keep
 * the aperture and all commands blocked until both stages are idle.
 * Never replay an operation which might already have reached the chip.
 */
static int gerda_nor_ready(struct gerda_nor_hw *hw)
{
	if (!hw->pending)
		return 0;
	if (readl(hw->pending))
		return -EBUSY;
	if (hw->pending == hw->prog + NOR_PROG_START &&
	    (readl(gerda_nor_bank(hw) + NOR_STATUS) & 0xf))
		return -EBUSY;
	gerda_nor_write_disable(hw);
	hw->pending = NULL;
	return 0;
}

static void gerda_nor_finish(struct gerda_nor_hw *hw, void __iomem *reg, int ret)
{
	if (ret)
		hw->pending = reg;
	else
		gerda_nor_write_disable(hw);
}

static noinline int gerda_nor_start(struct gerda_nor_hw *hw)
{
	int ret;

	writel(1, hw->prog + NOR_PROG_START);
	cond_resched();
	ret = gerda_nor_wait(hw->prog + NOR_PROG_START, ~0U, 0);
	if (ret)
		return ret;
	return gerda_nor_wait(gerda_nor_bank(hw) + NOR_STATUS, 0xf, 0);
}

/*
 * Image+0x2406e4: 8-byte units padded with 0xff, until the flash address is
 * 32-byte aligned, the source is word aligned and at least 32 bytes remain.
 */
static noinline int gerda_nor_program_unaligned(struct gerda_nor_hw *hw, u32 addr,
						size_t len, size_t *retlen,
						const u8 *buf)
{
	int ret;

	while (len) {
		u32 offset = addr & 7, chunk = min_t(size_t, 8 - offset, len);
		u8 data[8];

		if (!(addr & 31) && !((uintptr_t)buf & 3) && len > 31)
			break;
		memset(data, 0xff, sizeof(data));
		memcpy(data + offset, buf, chunk);
		writel((hw->cs << 8) + 1, hw->prog + NOR_PROG_COUNT);
		writel(addr & ~7U, hw->prog + NOR_PROG_ADDR);
		writel(get_unaligned_le32(data), hw->prog + NOR_PROG_DATA);
		writel(get_unaligned_le32(data + 4), hw->prog + NOR_PROG_DATA + 4);
		ret = gerda_nor_start(hw);
		if (ret)
			return ret;
		*retlen += chunk;
		addr += chunk;
		buf += chunk;
		len -= chunk;
	}
	return 0;
}

/* Image+0x2407fc. Bursts are naturally aligned powers of two up to 256. */
static noinline __used int gerda_nor_program(struct gerda_nor_hw *hw, u32 to, size_t len,
				      size_t *retlen, const u8 *buf)
{
	size_t done;
	int ret;

	/* Image+0x240840: write enable, then the program-only mode bit. */
	writel(6, gerda_nor_bank(hw) + NOR_OPCODE);
	writel(1, gerda_nor_bank(hw) + NOR_PROG_MODE);
	writel(1, gerda_nor_bank(hw) + NOR_ADDR_MODE);
	ret = gerda_nor_program_unaligned(hw, hw->phys + to, len, retlen, buf);
	done = *retlen;
	while (!ret && len - done >= 32) {
		u32 addr = hw->phys + to + done, i;
		u32 burst = 1U << min_t(u32, addr ? __ffs(addr) : 31,
					__fls(len - done));

		if (burst > 256)
			burst = 256;
		/* An unaligned source stays on the 8-byte path above. */
		if (burst < 32)
			break;
		writel((hw->cs << 8) + burst / 8, hw->prog + NOR_PROG_COUNT);
		writel(addr, hw->prog + NOR_PROG_ADDR);
		for (i = 0; i < burst / 4; i++)
			writel(get_unaligned_le32(buf + done + 4 * i),
			       hw->prog + NOR_PROG_DATA + 4 * i);
		ret = gerda_nor_start(hw);
		if (!ret) {
			*retlen += burst;
			done += burst;
		}
	}
	if (!ret && done != len)
		ret = gerda_nor_program_unaligned(hw, hw->phys + to + done,
						  len - done, retlen, buf + done);
	gerda_nor_finish(hw, hw->prog + NOR_PROG_START, ret);
	return ret;
}

/*
 * Sleep first, then poll, halving the estimate down to 4 ms like stock.
 * Stock waits forever. Give up after four estimates plus five seconds;
 * the bound is a port choice and no datasheet limit.
 */
static noinline int gerda_nor_erase_wait(void __iomem *reg, u64 usecs)
{
	u64 waited = 0, limit = 4 * usecs + 5 * USEC_PER_SEC;

	do {
		if (waited > limit)
			return -ETIMEDOUT;
		if (usecs > 20000)
			msleep(div_u64(usecs, 1000));
		else
			usleep_range(usecs - 2000, usecs);
		waited += usecs;
		usecs = max_t(u64, usecs >> 1, 4000);
	} while (readl(reg));
	return 0;
}

/* Image+0x241460. A whole-device request issues one chip erase. */
static noinline __used int gerda_nor_erase_range(struct gerda_nor_hw *hw,
						struct erase_info *instr, u32 size, u32 block)
{
	void __iomem *bank = gerda_nor_bank(hw);
	u32 shift = hw->mult - 1, select = 4 * (hw->cs & 1);
	u32 addr = instr->addr, len = instr->len;
	void __iomem *reg;
	int ret;

	if (len == size) {
		reg = bank + NOR_ERASE_CHIP + select;
		writel(6, bank + NOR_OPCODE);
		writel(1, reg);
		writel(1, bank + NOR_ADDR_MODE);
		ret = gerda_nor_erase_wait(reg, 3000ULL * ((size >> shift) >> 12));
		gerda_nor_finish(hw, reg, ret);
		return ret;
	}
	reg = bank + NOR_ERASE_SECTOR + select;
	for (; len; addr += block, len -= block) {
		writel(6, bank + NOR_OPCODE);
		writel((addr & 0x1fffffff) >> shift, bank + NOR_ERASE_ADDR);
		writel(1, reg);
		writel(1, bank + NOR_ADDR_MODE);
		ret = gerda_nor_erase_wait(reg, 3000ULL * ((block >> shift) >> 12));
		gerda_nor_finish(hw, reg, ret);
		if (ret) {
			instr->fail_addr = addr;
			return ret;
		}
	}
	return 0;
}

/* The boot command selects mtdblock1 by ordinal. A valid magic word in
 * the aperture alone says nothing about partition order or boundaries.
 * The upper controller resources are checked, and mapped only for writes.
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
	int ret;

	*retlen = 0;
	if (from < 0 || from > mtd->size || len > mtd->size - from)
		return -EINVAL;
	if (!len)
		return 0;
	/* The default ROM has no controller mapping or write callbacks.
	 * Only writable devices need to serialize aperture reads.
	 */
	if (nor->hw.regs) {
		mutex_lock(&nor->lock);
		ret = gerda_nor_ready(&nor->hw);
		if (ret) {
			mutex_unlock(&nor->lock);
			return ret;
		}
	}
	memcpy_fromio(buf, nor->window + (size_t)from, len);
	if (nor->hw.regs)
		mutex_unlock(&nor->lock);
	*retlen = len;
	return 0;
}

/* Checked on absolute flash offsets, below every partition's own flags. */
static noinline bool gerda_nor_allowed(u64 start)
{
	return writable || (data_writable && start >= NOR_DATA_START);
}

static int mn_write(struct mtd_info *mtd, loff_t to, size_t len,
		    size_t *retlen, const u_char *buf)
{
	struct mn_nor *nor = container_of(mtd, struct mn_nor, mtd);
	int ret;

	*retlen = 0;
	if (to < 0 || to > mtd->size || len > mtd->size - to)
		return -EINVAL;
	if (!len)
		return 0;
	if (!gerda_nor_allowed(to))
		return -EROFS;
	mutex_lock(&nor->lock);
	ret = gerda_nor_ready(&nor->hw);
	if (!ret)
		ret = gerda_nor_program(&nor->hw, to, len, retlen, buf);
	mutex_unlock(&nor->lock);
	return ret;
}

static int mn_erase(struct mtd_info *mtd, struct erase_info *instr)
{
	struct mn_nor *nor = container_of(mtd, struct mn_nor, mtd);
	int ret;

	if (!IS_ALIGNED(instr->len | instr->addr, SZ_4K) || instr->addr > mtd->size ||
	    instr->len > mtd->size - instr->addr)
		return -EINVAL;
	if (!instr->len)
		return 0;
	if (!gerda_nor_allowed(instr->addr)) {
		instr->fail_addr = instr->addr;
		return -EROFS;
	}
	mutex_lock(&nor->lock);
	ret = gerda_nor_ready(&nor->hw);
	if (!ret)
		ret = gerda_nor_erase_range(&nor->hw, instr, mtd->size, mtd->erasesize);
	mutex_unlock(&nor->lock);
	return ret;
}

/* Image+0x240d18 uses the mx66l51235f table to publish this geometry
 * for the 64 MiB aperture. The read-only default keeps the ROM flags
 * and leaves the write and erase operations absent.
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

/* Before the header is read, stock enables the early console and refuses
 * external hubs. Never impose a receiver policy on the VExpress fixtures.
 */
static bool debug_enabled = true;
static bool hubs_enabled;

bool gerda_console_allowed(void)
{
	return READ_ONCE(debug_enabled);
}

bool gerda_external_hub_allowed(void)
{
	return READ_ONCE(hubs_enabled) || !of_machine_is_compatible("panasonic,gerdac-hwe") ||
	       of_machine_is_compatible("arm,vexpress,v2p-ca9");
}

/* Snapshot the fixed header before registration exposes write callbacks.
 * The console and hub hooks only consume published values.
 */
static void gerda_nor_sample_header(struct mn_nor *nor)
{
	void __iomem *header = nor->window + 0x3bf8000;

	nor->debug_serial = readl(header + NOR_HEADER_DEBUG) == NOR_HEADER_MAGIC;
	nor->usb_hub = readl(header + NOR_HEADER_USB_HUB) == NOR_HEADER_MAGIC;
}

static ssize_t debug_serial_show(struct device *dev, struct device_attribute *attr,
				 char *buf)
{
	struct mn_nor *nor = dev_get_drvdata(dev);

	return sysfs_emit(buf, "%d\n", nor->debug_serial);
}
static DEVICE_ATTR_RO(debug_serial);

static ssize_t usb_hub_show(struct device *dev, struct device_attribute *attr,
			    char *buf)
{
	struct mn_nor *nor = dev_get_drvdata(dev);

	return sysfs_emit(buf, "%d\n", nor->usb_hub);
}
static DEVICE_ATTR_RO(usb_hub);

static struct attribute *mn_nor_attrs[] = {
	&dev_attr_debug_serial.attr,
	&dev_attr_usb_hub.attr,
	NULL,
};
ATTRIBUTE_GROUPS(mn_nor);

static int mn_nor_probe(struct platform_device *pdev)
{
	static const char * const parsers[] = { "ofpart", NULL };
	bool vm = of_machine_is_compatible("arm,vexpress,v2p-ca9");
	struct device *dev = &pdev->dev;
	struct resource *res, *regs;
	struct mn_nor *nor;
	struct mtd_info *mtd;
	int ret;

	if (!of_machine_is_compatible("panasonic,gerdac-hwe"))
		return -ENODEV;
	if (!mn_nor_layout(pdev))
		return dev_err_probe(dev, -EINVAL, "unexpected Gerda NOR layout\n");
	res = platform_get_resource(pdev, IORESOURCE_MEM, 0);
	nor = devm_kzalloc(dev, sizeof(*nor), GFP_KERNEL);
	if (!nor)
		return -ENOMEM;
	mutex_init(&nor->lock);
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
	if (writable || data_writable) {
		if (vm)
			return dev_err_probe(dev, -EINVAL, "no NOR controller in the VM\n");
		/* The Ethernet bridge registers sit inside this page, so map
		 * it without claiming it.
		 */
		regs = platform_get_resource(pdev, IORESOURCE_MEM, 1);
		nor->hw.regs = devm_ioremap(dev, regs->start, resource_size(regs));
		if (!nor->hw.regs)
			return -ENOMEM;
		nor->hw.prog = devm_platform_ioremap_resource(pdev, 2);
		if (IS_ERR(nor->hw.prog))
			return PTR_ERR(nor->hw.prog);
		nor->hw.cs = 2;
		nor->hw.phys = res->start;
		ret = gerda_nor_setup(&nor->hw);
		if (ret)
			return dev_err_probe(dev, ret, "NOR controller setup failed\n");
		mtd->type = MTD_NORFLASH;
		mtd->flags = MTD_CAP_NORFLASH;
		mtd->_write = mn_write;
		mtd->_erase = mn_erase;
	}
	if (!vm)
		gerda_nor_sample_header(nor);
	ret = mtd_device_parse_register(mtd, parsers, NULL, NULL, 0);
	if (ret)
		return ret;
	platform_set_drvdata(pdev, nor);
	if (!vm) {
		WRITE_ONCE(debug_enabled, force_console || nor->debug_serial);
		WRITE_ONCE(hubs_enabled, nor->usb_hub);
	}
	return 0;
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
		.dev_groups = mn_nor_groups,
	},
	.probe = mn_nor_probe,
};
builtin_platform_driver(mn_nor);
