// SPDX-License-Identifier: GPL-2.0-only
/* Gerda-C's dedicated MN-SIOEXT port (ttySM0). See README.md for the
 * stock ARM callbacks used as the register contract.
 */
#include <linux/clk.h>
#include <linux/hrtimer.h>
#include <linux/interrupt.h>
#include <linux/io.h>
#include <linux/iopoll.h>
#include <linux/math64.h>
#include <linux/of.h>
#include <linux/platform_device.h>
#include <linux/serial_core.h>
#include <linux/tty_flip.h>

#define SIO_CONTROL	0x00
#define SIO_DIV		0x04
#define SIO_RX		0x08
#define SIO_RX_COUNT	0x0c
#define SIO_RX_LEVEL	0x10
#define SIO_RX_CTL	0x14
#define SIO_TX		0x18
#define SIO_TX_FREE	0x1c
#define SIO_TX_LEVEL	0x20
#define SIO_TX_CTL	0x28
#define SIO_FORMAT	0x40
#define SIO_BUSY	0x44
#define SIO_STATUS	0x50
#define SIO_FLOW	0x54

#define FIFO_IRQ	BIT(7)
#define FIFO_ENABLE	BIT(0)
#define RX_ACTIVE	BIT(14)
#define TX_ACTIVE	BIT(15)
#define SIO_FRAME	BIT(2)
#define SIO_PARITY	BIT(3)
#define SIO_OVERRUN	BIT(6)
#define SIO_ERRORS	(SIO_FRAME | SIO_PARITY | SIO_OVERRUN)

/* The 8.11 tree gives a GPIO number but has no GPIO controller phandle.
 * Read only the stock CTS input bit. This driver never drives GPIOs.
 */
#define GERDA_REV	0x9c010344
#define GERDA_CTS_WORD	0x9c016048
#define GERDA_CTS_BIT	BIT(17) /* GPIO 81 */
#define SIO_FIFO	64

struct gerda_sio {
	struct uart_port port;
	struct hrtimer timer;
	void __iomem *cts;
	int tx_irq;
	u32 revision;
	u32 baud;
	bool running;
	bool rx_enabled;
};

static struct gerda_sio *to_sio(struct uart_port *port)
{
	return container_of(port, struct gerda_sio, port);
}

static void sio_update(void __iomem *reg, u32 clear, u32 set)
{
	writel((readl(reg) & ~clear) | set, reg);
}

/* Keep the sequences callable in isolation for differential ARM testing. */
static noinline void sio_enable(void __iomem *base)
{
	writel(SIO_FIFO, base + SIO_TX_LEVEL);
	sio_update(base + SIO_TX_CTL, FIFO_IRQ, 3);
	writel(60, base + SIO_RX_LEVEL);
	sio_update(base + SIO_RX_CTL, 0, FIFO_IRQ | 3);
}

static noinline void sio_disable(void __iomem *base)
{
	sio_update(base + SIO_CONTROL, 0, BIT(8));
	sio_update(base + SIO_RX_CTL, FIFO_IRQ | FIFO_ENABLE, 2);
	sio_update(base + SIO_TX_CTL, FIFO_IRQ | FIFO_ENABLE, 2);
	sio_update(base + SIO_FORMAT, RX_ACTIVE | TX_ACTIVE, 0);
}

/* clk is the port clock (PCLK / 2). Revision one has four fractional
 * selectors in bits 12..15 and a distinct integer divider.
 */
static noinline u32 sio_divisor(u32 clk, u32 revision, u32 baud)
{
	u32 rate = clk / 8, scaled, best = U32_MAX, div = 0;
	unsigned int i;

	if (revision != 1)
		return ((rate / baud) - 1) >> 1;

	scaled = div_u64((u64)rate * 10000 + baud / 2, baud);
	/* The stock loop stores its first candidate over the scaled
	 * numerator. Fractional candidates start from that integer slot.
	 */
	scaled -= 10000;
	for (i = 0; i < 5; i++) {
		u32 value = scaled - (i ? (10000 >> i) : 0);
		u32 error = value % 10000;

		if (value >= 10000)
			error = min(error, 10000 - error);
		if (error < best) {
			best = error;
			div = DIV_ROUND_CLOSEST(value, 10000);
			if (i)
				div |= BIT(11 + i);
		}
	}
	return div;
}

static noinline int sio_configure(void __iomem *base, u32 div, tcflag_t flags)
{
	u32 line = (flags & CSIZE) == CS7 ? 0 : BIT(7);
	u32 busy;

	if (flags & CSTOPB)
		line |= BIT(3);
	if (flags & PARENB)
		line |= flags & PARODD ? 0x70 : flags & CMSPAR ? 0x40 : 0x60;

	writel(0x03020011, base + SIO_FLOW);
	if (readl_poll_timeout_atomic(base + SIO_BUSY, busy,
				      !(busy & (TX_ACTIVE | RX_ACTIVE)), 1, 1000))
		return -ETIMEDOUT;
	writel(div, base + SIO_DIV);
	writel(3, base + SIO_FORMAT);
	sio_update(base + SIO_FORMAT, 0, TX_ACTIVE | RX_ACTIVE | 3 | line);
	sio_update(base + SIO_CONTROL, 0, 11);
	return 0;
}

static void sio_termios(struct uart_port *port, struct ktermios *termios,
			const struct ktermios *old)
{
	struct gerda_sio *sio = to_sio(port);
	u32 rate = port->uartclk / 8, baud, div;
	unsigned long flags;
	int ret;

	baud = uart_get_baud_rate(port, termios, old,
				  sio->revision == 1 ? DIV_ROUND_CLOSEST(rate, 4096) : 1,
				  sio->revision == 1 ? DIV_ROUND_CLOSEST(rate, 2) : rate);
	if (!baud)
		baud = 9600;
	div = sio_divisor(port->uartclk, sio->revision, baud);

	uart_port_lock_irqsave(port, &flags);
	sio_update(port->membase + SIO_CONTROL, 0, BIT(8));
	if (sio->revision == 1 && baud == sio->baud)
		div = readl(port->membase + SIO_DIV);
	ret = sio_configure(port->membase, div, termios->c_cflag);
	if (!ret) {
		sio->baud = baud;
		uart_update_timeout(port, termios->c_cflag, baud);
		port->ignore_status_mask = termios->c_iflag & IGNPAR ?
			SIO_PARITY | SIO_FRAME : 0;
		if ((termios->c_iflag & (IGNBRK | IGNPAR)) == (IGNBRK | IGNPAR))
			port->ignore_status_mask |= SIO_OVERRUN;
		sio->rx_enabled = termios->c_cflag & CREAD;
	}
	uart_port_unlock_irqrestore(port, flags);
	if (ret) {
		if (old)
			tty_termios_copy_hw(termios, old);
		dev_err_ratelimited(port->dev, "line remained busy during setup\n");
	}
}

static unsigned int sio_tx_empty(struct uart_port *port)
{
	u32 busy = readl(port->membase + SIO_BUSY);
	u32 free = readl(port->membase + SIO_TX_FREE);

	return !(busy & TX_ACTIVE) && free ? TIOCSER_TEMT : 0;
}

static void sio_stop_tx(struct uart_port *port)
{
	sio_update(port->membase + SIO_TX_CTL, FIFO_IRQ, 0);
}

static void sio_stop_rx(struct uart_port *port)
{
	to_sio(port)->rx_enabled = false;
	sio_update(port->membase + SIO_RX_CTL, FIFO_IRQ | FIFO_ENABLE, 0);
}

static void sio_break(struct uart_port *port, int state)
{
	unsigned long flags;

	uart_port_lock_irqsave(port, &flags);
	sio_update(port->membase + SIO_FORMAT, BIT(13), state ? BIT(13) : 0);
	uart_port_unlock_irqrestore(port, flags);
}

static void sio_set_mctrl(struct uart_port *port, unsigned int control)
{
	/* The MN-SIOEXT wired flow signals are automatic. */
}

static unsigned int sio_get_mctrl(struct uart_port *port)
{
	return TIOCM_CTS | TIOCM_CAR | TIOCM_DSR;
}

static void sio_start_tx(struct uart_port *port)
{
	if (to_sio(port)->running)
		sio_update(port->membase + SIO_TX_CTL, 0, FIFO_IRQ);
}

static void sio_transmit(struct gerda_sio *sio, u32 space)
{
	struct uart_port *port = &sio->port;
	struct tty_port *tport = &port->state->port;
	void __iomem *base = port->membase;
	u32 count = min3(space, DIV_ROUND_UP(sio->baud, 10000), (u32)SIO_FIFO);

	if (port->x_char) {
		writel(port->x_char, base + SIO_TX);
		port->icount.tx++;
		port->x_char = 0;
		return;
	}
	if (uart_tx_stopped(port) || kfifo_is_empty(&tport->xmit_fifo)) {
		sio_stop_tx(port);
		return;
	}
	while (count--) {
		unsigned char ch;
		u32 free;

		if (readl(sio->cts) & GERDA_CTS_BIT)
			break;
		if (!uart_fifo_get(port, &ch))
			break;
		writel(ch, base + SIO_TX);
		if (kfifo_is_empty(&tport->xmit_fifo))
			break;
		/* Defer to the next 1 ms timeout if the transmitter stalls. */
		if (readl_poll_timeout_atomic(base + SIO_TX_FREE, free,
					      free == SIO_FIFO, 1, 20))
			break;
		if (!count) {
			sio_start_tx(port);
			goto wake;
		}
	}
	sio_stop_tx(port);
wake:
	if (kfifo_len(&tport->xmit_fifo) < WAKEUP_CHARS)
		uart_write_wakeup(port);
}

static noinline void sio_ack(void __iomem *base, u32 status)
{
	u32 format = 0;

	if (status & (SIO_PARITY | SIO_FRAME)) {
		format = readl(base + SIO_FORMAT);
		writel(format & ~RX_ACTIVE, base + SIO_FORMAT);
	}
	writel(status, base + SIO_STATUS);
	writel(status & ~SIO_ERRORS, base + SIO_STATUS);
	if (status & (SIO_PARITY | SIO_FRAME))
		writel(format, base + SIO_FORMAT);
}

static void sio_receive(struct gerda_sio *sio)
{
	struct uart_port *port = &sio->port;
	void __iomem *base = port->membase;
	unsigned int budget = 256;

	while (budget--) {
		u32 status = readl(base + SIO_STATUS);
		u8 ch, flag = TTY_NORMAL;

		if (!readl(base + SIO_RX_COUNT))
			break;
		ch = readl(base + SIO_RX);
		port->icount.rx++;
		if (status & SIO_PARITY) {
			port->icount.parity++;
			flag = TTY_PARITY;
		} else if (status & SIO_FRAME) {
			port->icount.frame++;
			flag = TTY_FRAME;
		}
		if (status & SIO_OVERRUN)
			port->icount.overrun++;
		if (status & SIO_ERRORS)
			sio_ack(base, status);
		if (sio->rx_enabled)
			uart_insert_char(port, status, SIO_OVERRUN, ch, flag);
	}
	tty_flip_buffer_push(&port->state->port);
}

static irqreturn_t sio_irq(int irq, void *data)
{
	struct gerda_sio *sio = data;
	struct uart_port *port = &sio->port;
	unsigned long flags;
	u32 space;

	uart_port_lock_irqsave(port, &flags);
	if (sio->running) {
		if (readl(port->membase + SIO_RX_COUNT))
			sio_receive(sio);
		space = readl(port->membase + SIO_TX_FREE);
		if (space)
			sio_transmit(sio, space);
		hrtimer_start(&sio->timer, ms_to_ktime(1), HRTIMER_MODE_REL);
	}
	uart_port_unlock_irqrestore(port, flags);
	return IRQ_HANDLED;
}

static enum hrtimer_restart sio_poll(struct hrtimer *timer)
{
	struct gerda_sio *sio = container_of(timer, struct gerda_sio, timer);

	sio_irq(0, sio);
	return HRTIMER_NORESTART;
}

static int sio_startup(struct uart_port *port)
{
	struct gerda_sio *sio = to_sio(port);
	unsigned long flags;
	int ret;

	ret = request_irq(port->irq, sio_irq, 0, "sioext-rx", sio);
	if (ret)
		return ret;
	ret = request_irq(sio->tx_irq, sio_irq, 0, "sioext-tx", sio);
	if (ret) {
		free_irq(port->irq, sio);
		return ret;
	}
	uart_port_lock_irqsave(port, &flags);
	sio_enable(port->membase);
	sio->running = true;
	hrtimer_start(&sio->timer, ms_to_ktime(1), HRTIMER_MODE_REL);
	uart_port_unlock_irqrestore(port, flags);
	return 0;
}

static void sio_shutdown(struct uart_port *port)
{
	struct gerda_sio *sio = to_sio(port);
	unsigned long flags;

	uart_port_lock_irqsave(port, &flags);
	sio->running = false;
	sio_disable(port->membase);
	uart_port_unlock_irqrestore(port, flags);
	hrtimer_cancel(&sio->timer);
	free_irq(port->irq, sio);
	free_irq(sio->tx_irq, sio);
}

static const char *sio_type(struct uart_port *port)
{
	return "MN-SIOEXT";
}

static void sio_config_port(struct uart_port *port, int flags)
{
	port->type = PORT_GENERIC;
}

static const struct uart_ops sio_ops = {
	.tx_empty = sio_tx_empty,
	.set_mctrl = sio_set_mctrl,
	.get_mctrl = sio_get_mctrl,
	.stop_tx = sio_stop_tx,
	.start_tx = sio_start_tx,
	.stop_rx = sio_stop_rx,
	.break_ctl = sio_break,
	.startup = sio_startup,
	.shutdown = sio_shutdown,
	.set_termios = sio_termios,
	.type = sio_type,
	.config_port = sio_config_port,
};

static struct uart_driver sio_driver = {
	.driver_name = "sioext-serial",
	.dev_name = "ttySM",
	.major = 4,
	.minor = 128,
	.nr = 1,
};

static int sio_probe(struct platform_device *pdev)
{
	struct device *dev = &pdev->dev;
	struct gerda_sio *sio;
	struct resource *res;
	struct uart_port *port;
	void __iomem *revision;
	struct clk *clk;
	int irq;
	u32 fifo, timeout, cts;

	if (!of_machine_is_compatible("panasonic,gerdac-hwe"))
		return -ENODEV;
	res = platform_get_resource(pdev, IORESOURCE_MEM, 0);
	if (!res || res->start != 0x9c01c300 || resource_size(res) != 0x100 ||
	    of_property_read_u32(dev->of_node, "fifo-size", &fifo) || fifo != SIO_FIFO ||
	    of_property_read_u32(dev->of_node, "timeout", &timeout) || timeout != 1 ||
	    of_property_read_u32(dev->of_node, "cts-gpio-number", &cts) || cts != 81 ||
	    !of_property_read_bool(dev->of_node, "auto-flow-control") ||
	    !of_property_read_bool(dev->of_node, "force-auto-flow-control"))
		return -EINVAL;

	sio = devm_kzalloc(dev, sizeof(*sio), GFP_KERNEL);
	if (!sio)
		return -ENOMEM;
	port = &sio->port;
	port->membase = devm_platform_ioremap_resource(pdev, 0);
	if (IS_ERR(port->membase))
		return PTR_ERR(port->membase);
	clk = devm_clk_get_enabled(dev, NULL);
	if (IS_ERR(clk))
		return PTR_ERR(clk);
	if (clk_get_rate(clk) != 100000000)
		return -EINVAL;
	irq = platform_get_irq_byname(pdev, "tx");
	if (irq < 0)
		return irq;
	sio->tx_irq = irq;
	irq = platform_get_irq_byname(pdev, "rx");
	if (irq < 0)
		return irq;
	port->irq = irq;
	revision = devm_ioremap(dev, GERDA_REV, sizeof(u32));
	sio->cts = devm_ioremap(dev, GERDA_CTS_WORD, sizeof(u32));
	if (!revision || !sio->cts)
		return -ENOMEM;
	sio->revision = readl(revision);
	hrtimer_setup(&sio->timer, sio_poll, CLOCK_MONOTONIC, HRTIMER_MODE_REL);

	port->dev = dev;
	port->iotype = UPIO_MEM;
	port->type = PORT_GENERIC;
	port->flags = UPF_FIXED_PORT | UPF_FIXED_TYPE;
	port->uartclk = clk_get_rate(clk) / 2;
	port->mapbase = res->start;
	port->mapsize = resource_size(res);
	port->fifosize = fifo;
	port->ops = &sio_ops;
	platform_set_drvdata(pdev, port);
	return uart_add_one_port(&sio_driver, port);
}

static void sio_remove(struct platform_device *pdev)
{
	uart_remove_one_port(&sio_driver, platform_get_drvdata(pdev));
}

static const struct of_device_id sio_match[] = {
	{ .compatible = "panasonic,mn-sioext" },
	{}
};

static struct platform_driver sio_platform = {
	.driver = {
		.name = "gerda-sioext",
		.of_match_table = sio_match,
	},
	.probe = sio_probe,
	.remove = sio_remove,
};

static int __init gerda_sio_init(void)
{
	int ret;

	if (!of_machine_is_compatible("panasonic,gerdac-hwe"))
		return -ENODEV;
	ret = uart_register_driver(&sio_driver);
	if (ret)
		return ret;
	ret = platform_driver_register(&sio_platform);
	if (ret)
		uart_unregister_driver(&sio_driver);
	return ret;
}
device_initcall(gerda_sio_init);
