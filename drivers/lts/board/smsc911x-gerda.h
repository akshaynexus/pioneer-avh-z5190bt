/* SPDX-License-Identifier: GPL-2.0-only */
/*
 * The 8.11 board reaches its LAN9221-class chip through an indirect 16-bit
 * bridge, not a memory-mapped window. The stock built-in driver replaces the
 * register operations with the sequences below (gerdac_smsc911x_ops).
 * Included by smsc911x.c in the private tree; see board/integrate.sh.
 */
#define GERDA_BRIDGE_DIR	0x130	/* 1 = write, 0 = read */
#define GERDA_BRIDGE_ADDR	0x134	/* chip register offset */
#define GERDA_BRIDGE_WDATA	0x13c
#define GERDA_BRIDGE_RDATA	0x140
#define GERDA_BRIDGE_START	0x148	/* write 1, reads nonzero while busy */
#define GERDA_BRIDGE_SIZE	0x14d

/*
 * 8.11 suppresses RDATA only if the tenth sample is the first idle one.
 * When all ten are busy it delays once more and still samples RDATA.
 * Keep this boundary identical for each half-word, including FIFO reads.
 */
static bool gerda_smsc_start(struct smsc911x_data *pdata)
{
	int i;

	writel(1, pdata->ioaddr + GERDA_BRIDGE_START);
	for (i = 0; i < 10; i++) {
		if (!readl(pdata->ioaddr + GERDA_BRIDGE_START))
			return i != 9;
		udelay(1000);
	}
	return true;
}

static u32 gerda_smsc_read16(struct smsc911x_data *pdata, u32 reg)
{
	/* Only the validated VM maps the LAN9118 registers directly. */
	if (pdata->gerda_vm_bus)
		return readw(pdata->ioaddr + reg);
	writel(0, pdata->ioaddr + GERDA_BRIDGE_DIR);
	writel(reg, pdata->ioaddr + GERDA_BRIDGE_ADDR);
	if (!gerda_smsc_start(pdata))
		return 0;
	return readw(pdata->ioaddr + GERDA_BRIDGE_RDATA);
}

static void gerda_smsc_write16(struct smsc911x_data *pdata, u32 reg, u32 val)
{
	if (pdata->gerda_vm_bus) {
		writew(val, pdata->ioaddr + reg);
		return;
	}
	writel(1, pdata->ioaddr + GERDA_BRIDGE_DIR);
	writel(reg, pdata->ioaddr + GERDA_BRIDGE_ADDR);
	writel(val, pdata->ioaddr + GERDA_BRIDGE_WDATA);
	gerda_smsc_start(pdata);
}

static u32 gerda_smsc_reg_read(struct smsc911x_data *pdata, u32 reg)
{
	u32 low = gerda_smsc_read16(pdata, reg);

	return low | gerda_smsc_read16(pdata, reg + 2) << 16;
}

static void gerda_smsc_reg_write(struct smsc911x_data *pdata, u32 reg, u32 val)
{
	gerda_smsc_write16(pdata, reg, val & 0xffff);
	gerda_smsc_write16(pdata, reg + 2, val >> 16);
}

static void gerda_smsc_rx_readfifo(struct smsc911x_data *pdata,
				   unsigned int *buf, unsigned int wordcount)
{
	unsigned long flags;

	spin_lock_irqsave(&pdata->dev_lock, flags);
	while (wordcount--)
		*buf++ = gerda_smsc_reg_read(pdata, RX_DATA_FIFO);
	spin_unlock_irqrestore(&pdata->dev_lock, flags);
}

static void gerda_smsc_tx_writefifo(struct smsc911x_data *pdata,
				    unsigned int *buf, unsigned int wordcount)
{
	unsigned long flags;

	spin_lock_irqsave(&pdata->dev_lock, flags);
	while (wordcount--)
		gerda_smsc_reg_write(pdata, TX_DATA_FIFO, *buf++);
	spin_unlock_irqrestore(&pdata->dev_lock, flags);
}

static const struct smsc911x_ops gerda_smsc911x_ops = {
	.reg_read = gerda_smsc_reg_read,
	.reg_write = gerda_smsc_reg_write,
	.rx_readfifo = gerda_smsc_rx_readfifo,
	.tx_writefifo = gerda_smsc_tx_writefifo,
};
