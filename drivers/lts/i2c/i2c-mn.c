// SPDX-License-Identifier: GPL-2.0-only
// Gerda MN I2C channel 3. The emulator and board share the IRQ and FIFO paths.
#include <linux/clk.h>
#include <linux/io.h>
#include <linux/delay.h>
#include <linux/uaccess.h>
#include <linux/platform_device.h>
#include <linux/pm.h>
#include <linux/completion.h>
#include <linux/i2c.h>
#include <linux/interrupt.h>
#include <linux/irq.h>
#include <linux/irqdesc.h>
#include <linux/module.h>
#include <linux/mutex.h>
#include <linux/of.h>
#include <linux/workqueue.h>

#define CTRL       0x00
#define DATA       0x04
#define DIVIDER    0x10
#define SCL_HIGH   0x14
#define SCL_LOW    0x18
#define HOLD       0x1c
#define IFCT       0x20
#define IE         0x24
#define CLEAR      0x28
#define STATUS     0x2c
#define RESET_FIFO 0x34
#define READY      0x38
#define READ_MODE  0x44

#define TRANSMIT   0x35f
#define RECEIVE    0x1bf
#define ADDR       BIT(8)
#define BUSY       BIT(8)
#define LAST       BIT(0)

/* Synthetic slaves on the isolated register fixture only. */
#define VM_SETTLE       0x32
#define VM_SPURIOUS     0x33
#define VM_RX_RELEASE   0x34
#define VM_LATE_NACK    0x35
#define VM_NO_BUSY      0x36
#define VM_PROGRESS     0x37
#define VM_STUCK        0x38
#define VM_STALL        0x39

static const u16 vm_settling[] = { 0x1001, 1, 0x101, 1, 5, 5, 1 };

static bool vm;
module_param(vm, bool, 0400);

static bool test_sleep;
module_param(test_sleep, bool, 0400);
MODULE_PARM_DESC(test_sleep, "VExpress only, exercise system suspend and resume before the first transfer");

static bool lose_first_irq;
module_param(lose_first_irq, bool, 0400);
MODULE_PARM_DESC(lose_first_irq, "VExpress only, discard first completion for the timeout test");

struct mn_bus {
	struct i2c_adapter adap;
	struct clk *clock;
	void __iomem *base;
	bool powered;
	struct mutex lock;
	struct completion done;
	struct work_struct transfer;
	struct i2c_msg *msg;
	int irq, result;
	u16 pos;
	bool lose_irq, cancel;
	u32 regs[20], log[384];
	unsigned int count, rate, events;
	bool busy, reverse_address;
	u8 next, fixture, poll;
};

/* Isolated fixture for the FIFO controller, with no physical mapping.
 * Each ioctl starts from a fresh idle state. The transmitted address selects
 * a deterministic RX stream or a negative acknowledgment. */
static u32 mn_read(struct mn_bus *b, u32 reg)
{
	u32 val;

	if (b->base)
		return readl(b->base + reg);
	val = b->regs[reg / 4];

	switch (reg) {
	case READY:
		val = 5;
		break;
	case STATUS:
		val = b->busy ? 0x103 : 1;
		if (b->fixture == VM_SETTLE && b->poll < ARRAY_SIZE(vm_settling))
			val = vm_settling[b->poll++];
		else if (b->fixture == VM_STUCK)
			val = 0x1001;
		else if (b->fixture == VM_NO_BUSY ||
			 (b->fixture == VM_RX_RELEASE && b->events > 1))
			val = 1;
		break;
	case IFCT:
		if (b->fixture == VM_SPURIOUS && !b->events)
			val = 0;
		else if (b->fixture == VM_LATE_NACK && b->events)
			val = 0x402;
		b->events++;
		break;
	case DATA:
		val = 0xa0 + b->next++;
		break;
	}
	if (b->count < ARRAY_SIZE(b->log))
		b->log[b->count++] = (reg << 16) | val;
	return val;
}

static void mn_write(struct mn_bus *b, u32 reg, u32 val)
{
	if (b->base) {
		writel(val, b->base + reg);
		return;
	}
	if (b->count < ARRAY_SIZE(b->log))
		b->log[b->count++] = BIT(31) | (reg << 16) | val;
	b->regs[reg / 4] = val;
	if (reg == DATA && (val & ADDR)) {
		b->busy = true;
		b->fixture = (val & 0xff) >> 1;
		b->events = 0;
		if (b->fixture == 0x55) {
			b->regs[IFCT / 4] = 0x402;
		} else {
			/* A simulated reversed-address slave still transfers the
			 * requested payload direction after decoding its address.
			 */
			b->regs[IFCT / 4] = ((val & 1) ^ b->reverse_address) ? 0x810 : 0x600;
		}
	}
}

/* 8.11 i2c_mn_reset takes two native-endian 16-bit values. A zero
 * delay with a nonzero attempt count is a no-op. Bound user-supplied
 * delays to avoid tying up the bus through suspend or removal.
 */
static int mn_reset(struct mn_bus *b, u16 delay, u16 attempts)
{
	if (!attempts)
		return -EINVAL;
	if (!delay)
		return 0;
	if ((u32)delay * attempts > 100000)
		return -ERANGE;
	mn_write(b, RESET_FIFO, 1);
	while (attempts--) {
		if ((mn_read(b, READY) & 5) == 5)
			return 0;
		mn_write(b, RESET_FIFO, 1);
		fsleep(delay);
	}
	return -EFAULT;
}

/* Image+0x270954. The public argument is in units of 10 kHz. Keep
 * the two integer divisions separate to reproduce the ARM rounding.
 */
static int mn_program_rate(struct mn_bus *b, unsigned int rate)
{
	u32 khz = clamp(rate, 5U, 40U) * 10;
	u32 high_ns, hold_ns;
	int ret;

	ret = mn_reset(b, 250, 3);
	if (ret)
		return ret;
	if (khz < 100) {
		high_ns = 4720 + (472000 - 4720 * khz) / 50;
		hold_ns = 280 + (28000 - 280 * khz) / 50;
	} else {
		high_ns = 1320 + (1360000 - 3400 * khz) / 300;
		hold_ns = 120 + (64000 - 160 * khz) / 300;
	}
	mn_write(b, DIVIDER, 25000 / khz);
	mn_write(b, SCL_HIGH, high_ns / 40);
	mn_write(b, SCL_LOW, high_ns / 40);
	mn_write(b, HOLD, hold_ns / 40);
	udelay(1);
	b->rate = khz / 10;
	return 0;
}

/* One interrupt event. A write completion permits up to 8 more bytes, while
 * a receive event drains a single byte and controls ACK for the next byte. */
static int mn_service(struct mn_bus *b, struct i2c_msg *m, u16 *pos)
{
	u32 flags = mn_read(b, IFCT);
	u32 status = mn_read(b, STATUS);
	bool check_busy = !(m->flags & I2C_M_RD) || !*pos;
	u16 end;
	int done = 0;

	/* At +0x270de0 an IRQ with no event leaves both the transfer and
	 * the timeout armed. It does not acknowledge or consume a byte.
	 */
	if (!(flags & 0xc00))
		return 0;
	/* IGNORE_NAK skips the address status check only. The 8.11 IRQ path
	 * still rejects a latched error (including the fixture's 0x402).
	 * After the first RX byte +0x270f60 checks IFCT alone. BUSY may
	 * already be low when the last byte becomes available.
	 */
	if ((check_busy && !(m->flags & I2C_M_IGNORE_NAK) && (status & 0xb00) != BUSY) ||
	    (flags & 0xe)) {
		done = -EREMOTEIO;
	} else if (m->flags & I2C_M_RD) {
		if (!(flags & 0x10) || flags & 0x1a1) {
			done = -EREMOTEIO;
		} else {
			m->buf[(*pos)++] = mn_read(b, DATA);
			if (*pos == m->len) {
				done = 1;
			} else {
				u32 ctl = mn_read(b, CTRL) & ~LAST;

				if (*pos == m->len - 1 || (m->flags & I2C_M_NO_RD_ACK))
					ctl |= LAST;
				mn_write(b, CTRL, ctl);
			}
		}
	} else if (!(flags & 0x200) || flags & 0x151) {
		done = -EREMOTEIO;
	} else if (*pos == m->len) {
		done = 1;
	} else {
		end = min_t(unsigned int, m->len, *pos + 8);
		while (*pos < end) {
			if (!(mn_read(b, STATUS) & 2)) {
				done = -EIO;
				break;
			}
			mn_write(b, DATA, m->buf[(*pos)++]);
		}
	}
	mn_write(b, CLEAR, flags & 0x3ff);
	return done;
}

/*
 * The worker models the peripheral raising an IRQ for each FIFO event.
 * The adapter thread owns the message until the worker has returned.
 * Neither the IRQ nor the worker takes the sleeping adapter lock.
 */
static irqreturn_t mn_irq(int irq, void *cookie)
{
	struct mn_bus *b = cookie;
	u16 pos;

	if (!b->msg || b->result)
		return IRQ_NONE;
	pos = b->pos;
	b->result = mn_service(b, b->msg, &pos);
	WRITE_ONCE(b->pos, pos);
	if (b->result) {
		/* Stop a level interrupt at its source before waking the task. */
		mn_write(b, IE, 0);
		complete(&b->done);
	}
	return IRQ_HANDLED;
}

static bool mn_vm_event(struct mn_bus *b)
{
	int ret = generic_handle_irq_safe(b->irq);

	if (ret) {
		b->result = ret;
		complete(&b->done);
	}
	return b->result != 0;
}

static void mn_transfer_work(struct work_struct *work)
{
	struct mn_bus *b = container_of(work, struct mn_bus, transfer);
	/* Allow an address completion and one spurious event. */
	unsigned int limit = b->msg->len + 2;

	if (b->lose_irq) {
		b->lose_irq = false;
		return;
	}
	while (limit-- && !READ_ONCE(b->cancel)) {
		if (mn_vm_event(b))
			return;
		cond_resched();
	}
}

static int mn_wait(struct mn_bus *b, struct i2c_msg *m, u16 pos)
{
	unsigned long timeout = READ_ONCE(b->adap.timeout);
	bool gap = !b->base && !b->lose_irq &&
		   (b->fixture == VM_PROGRESS || b->fixture == VM_STALL);
	unsigned long left;

	b->msg = m;
	b->pos = pos;
	b->result = 0;
	WRITE_ONCE(b->cancel, false);
	reinit_completion(&b->done);
	/* Publish the complete buffer state before unmasking the level IRQ.
	 * Only VExpress supplies events from a software worker. */
	enable_irq(b->irq);
	if (gap)
		mn_vm_event(b); /* Deliver one event before the first timer expires. */
	else if (!b->base)
		schedule_work(&b->transfer);
	/* The stock timer at +0x271960 compares the current FIFO position
	 * with its previous sample. Only progress earns another interval.
	 */
	for (;;) {
		u16 current_pos;

		left = wait_for_completion_timeout(&b->done, timeout);
		if (left)
			break;
		current_pos = READ_ONCE(b->pos);
		if (current_pos == pos)
			break;
		pos = current_pos;
		if (gap && b->fixture == VM_PROGRESS) {
			gap = false;
			schedule_work(&b->transfer);
		}
	}
	WRITE_ONCE(b->cancel, true);
	/* complete() can wake this CPU before the last IRQ has unwound.
	 * Fence both paths before returning the original client buffer.
	 */
	if (!b->base)
		cancel_work_sync(&b->transfer);
	disable_irq(b->irq);
	b->msg = NULL;
	return left ? b->result : -ETIMEDOUT;
}

static int mn_message(struct mn_bus *b, struct i2c_msg *m)
{
	bool reverse = m->flags & I2C_M_REV_DIR_ADDR;
	bool rd = (m->flags & I2C_M_RD) ^ reverse;
	bool cont = m->flags & I2C_M_NOSTART;
	u32 addr = ADDR | (m->addr << 1) | rd;
	u32 mask = rd ? RECEIVE : TRANSMIT;
	bool start = !cont && !(mn_read(b, STATUS) & BUSY);
	u32 last = !rd || m->len == 1;
	u32 ctl;
	u16 pos = 0;
	int ret = 0;

	b->reverse_address = reverse;
	if (mn_read(b, IE) != mask) {
		if ((mn_read(b, STATUS) & 5) != 1)
			return -EREMOTEIO;
		mn_write(b, IE, mask);
	}
	ctl = mn_read(b, CTRL);
	/* 0x27152c sets READ_MODE only for a repeated one-byte read. */
	if (rd)
		mn_write(b, READ_MODE, !start && last);
	if (!start && (ctl & LAST) != last)
		mn_write(b, CTRL, (ctl & ~LAST) | last);
	if (cont)
		mn_write(b, DATA, m->buf[pos++]);
	else
		mn_write(b, DATA, addr);
	if (start)
		mn_write(b, CTRL, (ctl & 0x10) | 0xc | last);
	ret = mn_wait(b, m, pos);
	if (!b->result || ret == -ETIMEDOUT)
		mn_write(b, IE, 0);
	mn_write(b, CLEAR, 0x3ff);
	return ret > 0 ? 0 : ret ?: -ETIMEDOUT;
}

/* +0x27166c..+0x27170c gives each readiness condition its own bounded
 * poll budget, with a scheduling point after every unsuccessful read.
 */
static bool mn_ready(struct mn_bus *b, u32 mask, u32 expected)
{
	unsigned int i;

	for (i = 0; i < 65536; i++) {
		if ((mn_read(b, STATUS) & mask) == expected)
			return true;
		cond_resched();
	}
	return false;
}

static int mn_xfer(struct i2c_adapter *adap, struct i2c_msg *msgs, int num)
{
	struct mn_bus *b = i2c_get_adapdata(adap);
	int i, ret = 0;

	for (i = 0; i < num; i++) {
		struct i2c_msg *m = &msgs[i];

		if (m->flags & ~(I2C_M_RD | I2C_M_DMA_SAFE | I2C_M_NOSTART |
				 I2C_M_NO_RD_ACK | I2C_M_IGNORE_NAK | I2C_M_REV_DIR_ADDR) ||
		    m->addr > 0x7f)
			return -EOPNOTSUPP;
		if ((m->flags & I2C_M_NOSTART) &&
		    (!i || !msgs[i - 1].len || m->flags & (I2C_M_RD | I2C_M_REV_DIR_ADDR) ||
		     msgs[i - 1].flags & I2C_M_RD ||
		     msgs[i - 1].addr != m->addr))
			return -EOPNOTSUPP;
	}
	guard(mutex)(&b->lock);
	if (!b->powered)
		return -ESHUTDOWN;
	if (!b->base) {
		b->count = 0;
		b->busy = false;
		b->next = 0;
		b->fixture = num > 0 ? msgs[0].addr : 0;
		b->poll = 0;
		b->events = 0;
		b->regs[CTRL / 4] = 0;
	}
	if (!mn_ready(b, BIT(12), 0) || !mn_ready(b, BUSY, 0))
		return -EAGAIN;
	if ((mn_read(b, STATUS) & 5) != 1) {
		mn_write(b, RESET_FIFO, 6);
		if (!mn_ready(b, 5, 1))
			return -EAGAIN;
	}
	for (i = 0; i < num; i++) {
		if (!msgs[i].len)
			continue;
		ret = mn_message(b, &msgs[i]);
		if (ret)
			break;
	}
	if (mn_read(b, STATUS) & BUSY)
		mn_write(b, CTRL, (mn_read(b, CTRL) & 0x10) | 0xb);
	return ret ?: num;
}

static u32 mn_functions(struct i2c_adapter *adap)
{
	return I2C_FUNC_I2C;
}

/* Image+0x270b50. Only this algorithm opts into the i2c-dev extension.
 * Never hold the bus or the PM mutex while touching userspace.
 */
static int mn_control(struct i2c_adapter *adap, unsigned int cmd, unsigned long arg)
{
	struct mn_bus *b = i2c_get_adapdata(adap);
	u16 reset[2];
	u32 divider = 0;
	int ret = 0;

	if (!arg)
		return -EINVAL;
	if (cmd == 0x730 && copy_from_user(reset, (void __user *)arg, sizeof(reset)))
		return -EFAULT;
	i2c_lock_bus(adap, I2C_LOCK_ROOT_ADAPTER);
	scoped_guard(mutex, &b->lock) {
		if (!b->powered) {
			ret = -ESHUTDOWN;
		} else {
			b->count = 0;
			switch (cmd) {
			case 0x730:
				ret = mn_reset(b, reset[0], reset[1]);
				break;
			case 0x731:
				ret = mn_program_rate(b, arg);
				break;
			case 0x732:
				divider = mn_read(b, DIVIDER);
				if (!divider)
					ret = -EIO;
				break;
			default:
				ret = -ENOTTY;
			}
		}
	}
	i2c_unlock_bus(adap, I2C_LOCK_ROOT_ADAPTER);
	if (ret || cmd != 0x732)
		return ret;
	return put_user(2500U / divider, (u32 __user *)arg);
}

static const struct i2c_algorithm mn_algorithm = {
	.xfer = mn_xfer, .functionality = mn_functions, .mn_control = mn_control,
};

static ssize_t mn_trace_show(struct device *dev, struct device_attribute *attr, char *buf)
{
	struct mn_bus *b = i2c_get_adapdata(to_i2c_adapter(dev));
	unsigned int i, bytes = 0;

	guard(mutex)(&b->lock);
	for (i = 0; i < b->count; i++)
		bytes += sysfs_emit_at(buf, bytes, "%08x\n", b->log[i]);
	return bytes;
}
static DEVICE_ATTR(mn_trace, 0400, mn_trace_show, NULL);

// The stock platform record selects channel 3 at 0x9c059100. The lower
// seven address bits select a 32-bit register. Only a board description
// supplying the true interrupt and effective timing clock may opt in.
#define MN_BASE		0x9c059100
#define MN_SPAN		0x80
#define MN_TIMING_HZ	25000000
#define MN_NAME		"gerda-mn-i2c"
#define MN_COMPAT	"panasonic,gerdac-mn-i2c"

static int mn_enable(struct mn_bus *b)
{
	int ret;

	if (b->base) {
		ret = clk_prepare_enable(b->clock);
		if (ret)
			return ret;
		if (clk_get_rate(b->clock) != MN_TIMING_HZ) {
			clk_disable_unprepare(b->clock);
			return -EINVAL;
		}
		mn_write(b, IE, 0);
		mn_write(b, CLEAR, 0x3ff);
	}
	ret = mn_program_rate(b, b->rate ?: 10);
	if (ret)
		clk_disable_unprepare(b->clock);
	else
		b->powered = true;
	return ret;
}

static void mn_disable(void *data)
{
	struct mn_bus *b = data;

	guard(mutex)(&b->lock);
	if (!b->powered)
		return;
	/* IRQF_NO_AUTOEN keeps the controller masked outside mn_wait. */
	if (b->base) {
		mn_write(b, IE, 0);
		mn_write(b, CLEAR, 0x3ff);
		clk_disable_unprepare(b->clock);
	}
	b->powered = false;
}

static int mn_suspend(struct device *dev)
{
	struct mn_bus *b = dev_get_drvdata(dev);

	i2c_mark_adapter_suspended(&b->adap);
	mn_disable(b);
	return 0;
}

static int mn_resume(struct device *dev)
{
	struct mn_bus *b = dev_get_drvdata(dev);
	int ret;

	scoped_guard(mutex, &b->lock)
		ret = mn_enable(b);
	if (!ret)
		i2c_mark_adapter_resumed(&b->adap);
	return ret;
}
static DEFINE_SIMPLE_DEV_PM_OPS(mn_pm, mn_suspend, mn_resume);

static int mn_board_resources(struct platform_device *pdev, struct mn_bus *b)
{
	struct device *dev = &pdev->dev;
	struct resource *mem;
	struct irq_data *irq;
	u32 hz;
	int ret;

	if (vm || test_sleep || lose_first_irq || !of_machine_is_compatible("panasonic,gerdac-hwe") ||
	    of_machine_is_compatible("arm,vexpress,v2p-ca9") ||
	    !of_device_is_compatible(dev->of_node, MN_COMPAT) ||
	    !of_device_is_available(dev->of_node))
		return -ENODEV;
	mem = platform_get_resource(pdev, IORESOURCE_MEM, 0);
	if (!mem || mem->start != MN_BASE || resource_size(mem) != MN_SPAN ||
	    device_property_read_u32(dev, "clock-frequency", &hz) || hz != 100000)
		return -EINVAL;
	/* The 8.11 platform record uses GIC ID 144 (SPI 112). Do not
	 * confuse that ID with the dynamically assigned Linux IRQ. */
	irq = irq_get_irq_data(b->irq);
	if (!irq || irqd_to_hwirq(irq) != 144 ||
	    irqd_get_trigger_type(irq) != IRQ_TYPE_LEVEL_HIGH)
		return -EINVAL;
	b->clock = devm_clk_get(dev, "timing");
	if (IS_ERR(b->clock))
		return PTR_ERR(b->clock);
	ret = devm_clk_rate_exclusive_get(dev, b->clock);
	if (ret)
		return ret;
	b->base = devm_ioremap_resource(dev, mem);
	return PTR_ERR_OR_ZERO(b->base);
}

static struct platform_device *vm_device;
static int vm_irq;

static int mn_probe(struct platform_device *pdev)
{
	struct device *dev = &pdev->dev;
	struct mn_bus *b;
	int ret;

	b = devm_kzalloc(dev, sizeof(*b), GFP_KERNEL);
	if (!b)
		return -ENOMEM;
	mutex_init(&b->lock);
	init_completion(&b->done);
	INIT_WORK(&b->transfer, mn_transfer_work);
	b->irq = platform_get_irq(pdev, 0);
	if (b->irq < 0)
		return b->irq;
	if (vm) {
		if (pdev != vm_device || b->irq != vm_irq || dev->of_node)
			return -ENODEV;
		b->lose_irq = lose_first_irq;
	} else {
		ret = mn_board_resources(pdev, b);
		if (ret)
			return ret;
	}
	ret = mn_enable(b);
	if (ret)
		return ret;
	ret = devm_add_action_or_reset(dev, mn_disable, b);
	if (ret)
		return ret;
	ret = devm_request_irq(dev, b->irq, mn_irq, IRQF_NO_THREAD | IRQF_NO_AUTOEN,
			       vm ? "mn-i2c-vm" : MN_NAME, b);
	if (ret)
		return ret;
	b->adap.owner = THIS_MODULE;
	b->adap.dev.parent = dev;
	b->adap.dev.of_node = dev->of_node;
	b->adap.algo = &mn_algorithm;
	b->adap.retries = 3;
	b->adap.timeout = HZ;
	b->adap.nr = 3;
	strscpy(b->adap.name, "MN I2C Adapter(ch3)");
	i2c_set_adapdata(&b->adap, b);
	platform_set_drvdata(pdev, b);
	ret = i2c_add_numbered_adapter(&b->adap);
	if (ret)
		return ret;
	if (vm) {
		ret = device_create_file(&b->adap.dev, &dev_attr_mn_trace);
		if (ret)
			i2c_del_adapter(&b->adap);
	}
	return ret;
}

static void mn_remove(struct platform_device *pdev)
{
	struct mn_bus *b = platform_get_drvdata(pdev);

	if (vm)
		device_remove_file(&b->adap.dev, &dev_attr_mn_trace);
	i2c_del_adapter(&b->adap);
	cancel_work_sync(&b->transfer);
}

static const struct of_device_id mn_of_match[] = {
	{ .compatible = MN_COMPAT },
	{ }
};
MODULE_DEVICE_TABLE(of, mn_of_match);

static struct platform_driver mn_driver = {
	.driver = {
		.name = MN_NAME,
		.of_match_table = mn_of_match,
		.pm = pm_sleep_ptr(&mn_pm),
	},
	.probe = mn_probe,
	.remove = mn_remove,
};

/* Run only on the explicitly requested RAM fixture. Verify that the adapter
 * rejects a transfer while the register bank is asleep, then let userspace
 * compare the entire post-resume trace with stock ARM. */
static int __init mn_vm_sleep(struct device *dev)
{
	struct mn_bus *b = dev_get_drvdata(dev);
	u8 byte = 0;
	struct i2c_msg m = { .addr = 0x31, .len = 1, .buf = &byte };
	int ret;

	if (!b || b->base || !vm || mn_suspend(dev))
		return -EINVAL;
	/* A core-level transfer while suspended is a caller error. Check the
	 * Linux gate and exercise the driver's own check directly instead. */
	if (!test_bit(I2C_ALF_IS_SUSPENDED, &b->adap.locked_flags))
		return -EIO;
	ret = mn_xfer(&b->adap, &m, 1);
	if (ret != -ESHUTDOWN || b->powered)
		return -EIO;
	b->count = 0;
	ret = mn_resume(dev);
	if (ret)
		return ret;
	return test_bit(I2C_ALF_IS_SUSPENDED, &b->adap.locked_flags) ? -EIO : 0;
}

static int __init mn_init(void)
{
	struct resource irq;
	int ret;

	if (!vm) {
		struct device_node *np;

		if (test_sleep || lose_first_irq || of_machine_is_compatible("arm,vexpress,v2p-ca9") ||
		    !of_machine_is_compatible("panasonic,gerdac-hwe"))
			return -ENODEV;
		np = of_find_compatible_node(NULL, NULL, MN_COMPAT);
		ret = np && of_device_is_available(np) ? 0 : -ENODEV;
		of_node_put(np);
		return ret ?: platform_driver_register(&mn_driver);
	}
	if (!of_machine_is_compatible("arm,vexpress,v2p-ca9"))
		return -ENODEV;
	/* The descriptor belongs to the fixture, never to the board. */
	vm_irq = __irq_alloc_descs(-1, 1, 1, NUMA_NO_NODE, NULL, NULL);
	if (vm_irq < 0)
		return vm_irq;
	irq_set_chip_and_handler(vm_irq, &dummy_irq_chip, handle_simple_irq);
	irq_clear_status_flags(vm_irq, IRQ_NOREQUEST);
	ret = platform_driver_register(&mn_driver);
	if (ret)
		goto release_desc;
	vm_device = platform_device_alloc(MN_NAME, 3);
	if (!vm_device) {
		ret = -ENOMEM;
		goto unregister;
	}
	irq = (struct resource)DEFINE_RES_IRQ(vm_irq);
	ret = platform_device_add_resources(vm_device, &irq, 1);
	if (!ret)
		ret = platform_device_add(vm_device);
	if (ret) {
		platform_device_put(vm_device);
		goto unregister;
	}
	device_lock(&vm_device->dev);
	if (!device_is_bound(&vm_device->dev))
		ret = -ENODEV;
	else if (test_sleep)
		ret = mn_vm_sleep(&vm_device->dev);
	device_unlock(&vm_device->dev);
	if (!ret)
		return 0;
	platform_device_unregister(vm_device);
unregister:
	platform_driver_unregister(&mn_driver);
release_desc:
	irq_free_desc(vm_irq);
	return ret;
}

static void __exit mn_exit(void)
{
	if (vm)
		platform_device_unregister(vm_device);
	platform_driver_unregister(&mn_driver);
	if (vm)
		irq_free_desc(vm_irq);
}

module_init(mn_init);
module_exit(mn_exit);
MODULE_LICENSE("GPL");
MODULE_DESCRIPTION("Gerda MN channel 3 I2C controller and VExpress register fixture");
