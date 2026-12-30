// SPDX-License-Identifier: GPL-2.0-only
/* Gerda-C ttyS0. The second port (mn-sioext / ttySM0) is different. */
#include <linux/clk.h>
#include <linux/io.h>
#include <linux/of.h>
#include <linux/platform_device.h>
#include <linux/serial_8250.h>
#include <linux/serial_reg.h>

#define MN_CONTROL	0x10
#define MN_DIVISOR	0x24

static unsigned int mn_in(struct uart_port *p, unsigned int reg)
{
	void __iomem *base = p->membase;

	switch (reg) {
	case UART_RX:
		return readb(base);
	case UART_IER:
	case UART_MSR:
		return readl(base + 4 * reg);
	case UART_IIR:
	case UART_LSR:
		return readb(base + 4 * reg);
	case UART_LCR:
		return readl(base + MN_CONTROL) >> 8;
	case UART_MCR:
		return readl(base + MN_CONTROL) & 0xff;
	default:
		return 0;
	}
}

static void mn_out(struct uart_port *p, unsigned int reg, unsigned int value)
{
	void __iomem *base = p->membase;
	u32 preserved;

	switch (reg) {
	case UART_TX:
		writeb(value, base);
		break;
	case UART_IER:
		writel(value, base + 4);
		break;
	case UART_FCR:
		writel(value, base + 0x0c);
		break;
	case UART_LCR:
		/* No DLAB bank. A dedicated register holds the divisor. */
		preserved = readl(base + MN_CONTROL) & 0xff;
		writel(preserved | ((value & ~UART_LCR_DLAB) << 8), base + MN_CONTROL);
		break;
	case UART_MCR:
		preserved = readl(base + MN_CONTROL) & 0xff00;
		writel(preserved | (value & ~0x0d), base + MN_CONTROL);
		break;
	}
}

static u32 mn_read_divisor(struct uart_8250_port *up)
{
	return readl(up->port.membase + MN_DIVISOR);
}

static void mn_write_divisor(struct uart_8250_port *up, u32 divisor)
{
	writel(divisor, up->port.membase + MN_DIVISOR);
}

static int mn_uart_probe(struct platform_device *pdev)
{
	struct device *dev = &pdev->dev;
	struct uart_8250_port up = {};
	struct resource *res;
	struct clk *clk;
	int irq, line;
	u32 fifo;

	if (!of_machine_is_compatible("panasonic,gerdac-hwe"))
		return -ENODEV;
	res = platform_get_resource(pdev, IORESOURCE_MEM, 0);
	if (!res || res->start != 0x9c01c200 || resource_size(res) != 0x100 ||
	    of_property_read_u32(dev->of_node, "fifo-size", &fifo) || fifo != 8)
		return -EINVAL;
	irq = platform_get_irq(pdev, 0);
	if (irq < 0)
		return irq;
	clk = devm_clk_get_enabled(dev, NULL);
	if (IS_ERR(clk))
		return PTR_ERR(clk);

	up.port.uartclk = clk_get_rate(clk);
	if (up.port.uartclk != 100000000)
		return -EINVAL;
	up.port.irq = irq;
	up.port.dev = dev;
	up.port.iotype = UPIO_MEM;
	up.port.mapbase = res->start;
	up.port.mapsize = resource_size(res);
	up.port.flags = UPF_FIXED_TYPE | UPF_FIXED_PORT | UPF_SKIP_TEST | UPF_IOREMAP;
	up.port.type = PORT_16550A;
	up.port.fifosize = fifo;
	up.tx_loadsz = fifo;
	up.port.serial_in = mn_in;
	up.port.serial_out = mn_out;
	up.dl_read = mn_read_divisor;
	up.dl_write = mn_write_divisor;
	line = serial8250_register_8250_port(&up);
	if (line < 0)
		return line;
	platform_set_drvdata(pdev, (void *)(long)line);
	return 0;
}

static void mn_uart_remove(struct platform_device *pdev)
{
	serial8250_unregister_port((long)platform_get_drvdata(pdev));
}

static const struct of_device_id mn_uart_match[] = {
	{ .compatible = "panasonic,mn-uart" },
	{}
};

static struct platform_driver mn_uart = {
	.driver = {
		.name = "gerda-uart",
		.of_match_table = mn_uart_match,
	},
	.probe = mn_uart_probe,
	.remove = mn_uart_remove,
};
builtin_platform_driver(mn_uart);
