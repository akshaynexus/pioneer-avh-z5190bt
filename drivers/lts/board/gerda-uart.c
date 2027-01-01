// SPDX-License-Identifier: GPL-2.0-only
/* Gerda-C ttyS0. The second port (mn-sioext / ttySM0) is different. */
#include <linux/clk.h>
#include <linux/interrupt.h>
#include <linux/io.h>
#include <linux/irq.h>
#include <linux/irqdesc.h>
#include <linux/kfifo.h>
#include <linux/of.h>
#include <linux/platform_device.h>
#include <linux/serial_8250.h>
#include <linux/serial_reg.h>
#include "gerda-serial-vm.h"

#define MN_CONTROL	0x10
#define MN_DIVISOR	0x24
#define MN_FIFO_SIZE	8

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

/* The two serial drivers share this VExpress-only IRQ fixture. Descriptors
 * live across tty opens, while the serial cores own the request/free pairs.
 */
static void gerda_serial_dispatch(struct work_struct *work)
{
	struct gerda_serial_irq *line = container_of(work, struct gerda_serial_irq, work);

	if (irq_has_action(line->number))
		generic_handle_irq_safe(line->number);
}

static void gerda_serial_free_irq(void *arg)
{
	struct gerda_serial_irq *line = arg;

	cancel_work_sync(&line->work);
	irq_free_desc(line->number);
}

int gerda_serial_vm_irq(struct device *dev, struct gerda_serial_irq *line)
{
	int ret;

	if (!of_machine_is_compatible("arm,vexpress,v2p-ca9"))
		return -ENODEV;
	line->number = __irq_alloc_descs(-1, 1, 1, NUMA_NO_NODE, NULL, NULL);
	if (line->number < 0)
		return line->number;
	INIT_WORK(&line->work, gerda_serial_dispatch);
	irq_set_chip_and_handler(line->number, &dummy_irq_chip, handle_simple_irq);
	irq_clear_status_flags(line->number, IRQ_NOREQUEST);
	ret = devm_add_action_or_reset(dev, gerda_serial_free_irq, line);
	return ret ?: line->number;
}

/* VExpress test fixture. Model FIFO and status changes in SRAM and
 * deliver the rising edge to the 8250 core, with explicit TIOCM_LOOP.
 * All register accesses by serial-core still pass through mn_in/mn_out.
 */
struct mn_vm {
	DECLARE_KFIFO(rx, u8, MN_FIFO_SIZE);
	struct gerda_serial_irq irq;
};

static void mn_vm_status(struct uart_port *port)
{
	struct mn_vm *vm = port->private_data;
	unsigned int ier = mn_in(port, UART_IER);
	bool idle = mn_in(port, UART_IIR) & UART_IIR_NO_INT;
	u8 iir = UART_IIR_NO_INT;
	u8 lsr = UART_LSR_THRE | UART_LSR_TEMT;

	if (!kfifo_is_empty(&vm->rx))
		lsr |= UART_LSR_DR;
	if ((ier & UART_IER_RDI) && (lsr & UART_LSR_DR))
		iir = UART_IIR_RDI;
	else if (ier & UART_IER_THRI)
		iir = UART_IIR_THRI;
	writeb(lsr, port->membase + 4 * UART_LSR);
	writeb(iir, port->membase + 4 * UART_IIR);
	if (idle && iir != UART_IIR_NO_INT)
		gerda_serial_raise(&vm->irq);
}

static unsigned int mn_vm_in(struct uart_port *port, unsigned int reg)
{
	struct mn_vm *vm = port->private_data;
	u8 ch;

	if (reg == UART_RX && kfifo_get(&vm->rx, &ch)) {
		writeb(ch, port->membase);
		mn_vm_status(port);
	}
	return mn_in(port, reg);
}

static void mn_vm_out(struct uart_port *port, unsigned int reg, unsigned int value)
{
	struct mn_vm *vm = port->private_data;

	mn_out(port, reg, value);
	if (reg == UART_FCR && (value & UART_FCR_CLEAR_RCVR))
		kfifo_reset(&vm->rx);
	if (reg == UART_TX && (mn_in(port, UART_MCR) & UART_MCR_LOOP))
		kfifo_put(&vm->rx, readb(port->membase));
	mn_vm_status(port);
}

static int mn_uart_probe(struct platform_device *pdev)
{
	struct device *dev = &pdev->dev;
	bool vm = of_device_is_compatible(dev->of_node, "pioneer,gerda-uart-vm");
	struct uart_8250_port up = {};
	struct resource *res;
	struct clk *clk;
	int irq, line;
	u32 fifo;

	if (!of_machine_is_compatible("panasonic,gerdac-hwe") ||
	    vm != of_machine_is_compatible("arm,vexpress,v2p-ca9"))
		return -ENODEV;
	res = platform_get_resource(pdev, IORESOURCE_MEM, 0);
	if (!res || res->start != (vm ? 0x48001000 : 0x9c01c200) ||
	    resource_size(res) != 0x100 ||
	    of_property_read_u32(dev->of_node, "fifo-size", &fifo) || fifo != MN_FIFO_SIZE)
		return -EINVAL;
	irq = vm ? 0 : gerda_serial_check_irq(platform_get_irq(pdev, 0), 133,
					      IRQ_TYPE_EDGE_RISING);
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
	if (vm) {
		struct mn_vm *loop = devm_kzalloc(dev, sizeof(*loop), GFP_KERNEL);

		if (!loop)
			return -ENOMEM;
		irq = gerda_serial_vm_irq(dev, &loop->irq);
		if (irq < 0)
			return irq;
		INIT_KFIFO(loop->rx);
		up.port.irq = irq;
		up.port.private_data = loop;
		up.port.serial_in = mn_vm_in;
		up.port.serial_out = mn_vm_out;
	}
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
	{ .compatible = "pioneer,gerda-uart-vm" },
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
