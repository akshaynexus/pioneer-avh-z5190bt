// SPDX-License-Identifier: GPL-2.0-only
// Gerda MN I2C channel 3. The only backend is a VExpress register fixture.
#include <linux/i2c.h>
#include <linux/module.h>
#include <linux/mutex.h>
#include <linux/of.h>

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

static bool vm;
module_param(vm, bool, 0400);

struct mn_bus {
	struct i2c_adapter adap;
	struct mutex lock;
	u32 regs[20], log[384];
	unsigned int count;
	bool busy;
	u8 next;
};
static struct mn_bus bus;

/* Isolated fixture for the FIFO controller, with no physical mapping.
 * Each ioctl starts from a fresh idle state. The transmitted address selects
 * a deterministic RX stream or a negative acknowledgment. */
static u32 mn_read(struct mn_bus *b, u32 reg)
{
	u32 val = b->regs[reg / 4];

	switch (reg) {
	case READY:
		val = 5;
		break;
	case STATUS:
		val = b->busy ? 0x103 : 1;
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
	if (b->count < ARRAY_SIZE(b->log))
		b->log[b->count++] = BIT(31) | (reg << 16) | val;
	b->regs[reg / 4] = val;
	if (reg == DATA && (val & ADDR)) {
		b->busy = true;
		if (((val & 0xff) >> 1) == 0x55)
			b->regs[IFCT / 4] = 0x402;
		else
			b->regs[IFCT / 4] = (val & 1) ? 0x810 : 0x600;
	}
}

/* At the 8.11 platform rate of 100 kHz the clock routine programs these
 * four values after clearing the FIFO. No other clock is advertised. */
static int mn_program_rate(struct mn_bus *b)
{
	mn_write(b, RESET_FIFO, 1);
	if ((mn_read(b, READY) & 5) != 5)
		return -ETIMEDOUT;
	mn_write(b, DIVIDER, 250);
	mn_write(b, SCL_HIGH, 118);
	mn_write(b, SCL_LOW, 118);
	mn_write(b, HOLD, 7);
	return 0;
}

/* One interrupt event. A write completion permits up to 8 more bytes, while
 * a receive event drains a single byte and controls ACK for the next byte. */
static int mn_service(struct mn_bus *b, struct i2c_msg *m, u16 *pos)
{
	u32 flags = mn_read(b, IFCT);
	u32 status = mn_read(b, STATUS);
	u16 end;
	int done = 0;

	if (!(flags & 0xc00))
		return -ETIMEDOUT;
	if ((status & 0xb00) != BUSY || (flags & 0xe)) {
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

				mn_write(b, CTRL, ctl | (*pos == m->len - 1));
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

static int mn_message(struct mn_bus *b, struct i2c_msg *m)
{
	bool rd = m->flags & I2C_M_RD;
	bool cont = m->flags & I2C_M_NOSTART;
	u32 addr = ADDR | (m->addr << 1) | rd;
	u32 mask = rd ? RECEIVE : TRANSMIT;
	bool start = !cont && !(mn_read(b, STATUS) & BUSY);
	u32 last = !rd || m->len == 1;
	unsigned int limit = m->len + 1;
	u32 ctl;
	u16 pos = 0;
	int ret = 0;

	if (mn_read(b, IE) != mask) {
		if ((mn_read(b, STATUS) & 5) != 1)
			return -EREMOTEIO;
		mn_write(b, IE, mask);
	}
	ctl = mn_read(b, CTRL);
	if (rd)
		mn_write(b, READ_MODE, 0);
	if (!start && (ctl & LAST) != last)
		mn_write(b, CTRL, (ctl & ~LAST) | last);
	if (cont)
		mn_write(b, DATA, m->buf[pos++]);
	else
		mn_write(b, DATA, addr);
	if (start)
		mn_write(b, CTRL, (ctl & 0x10) | 0xc | last);
	/* VM interrupts are synchronous and bounded by the message length. */
	while (limit-- && !ret)
		ret = mn_service(b, m, &pos);
	mn_write(b, IE, 0);
	mn_write(b, CLEAR, 0x3ff);
	return ret > 0 ? 0 : ret ?: -ETIMEDOUT;
}

static int mn_xfer(struct i2c_adapter *adap, struct i2c_msg *msgs, int num)
{
	struct mn_bus *b = i2c_get_adapdata(adap);
	int i, ret = 0;

	for (i = 0; i < num; i++) {
		struct i2c_msg *m = &msgs[i];

		if (m->flags & ~(I2C_M_RD | I2C_M_DMA_SAFE | I2C_M_NOSTART) ||
		    m->addr > 0x7f || !m->len)
			return -EOPNOTSUPP;
		if ((m->flags & I2C_M_NOSTART) &&
		    (!i || m->flags & I2C_M_RD || msgs[i - 1].flags & I2C_M_RD ||
		     msgs[i - 1].addr != m->addr))
			return -EOPNOTSUPP;
	}
	guard(mutex)(&b->lock);
	b->count = 0;
	b->busy = false;
	b->next = 0;
	b->regs[CTRL / 4] = 0;
	if ((mn_read(b, STATUS) & BIT(12)) || (mn_read(b, STATUS) & BUSY))
		return -EAGAIN;
	if ((mn_read(b, STATUS) & 5) != 1) {
		mn_write(b, RESET_FIFO, 6);
		if ((mn_read(b, STATUS) & 5) != 1)
			return -EAGAIN;
	}
	for (i = 0; i < num; i++) {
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

static const struct i2c_algorithm mn_algorithm = {
	.xfer = mn_xfer, .functionality = mn_functions,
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

static int __init mn_init(void)
{
	int ret;

	if (!vm || !of_machine_is_compatible("arm,vexpress,v2p-ca9"))
		return -ENODEV;
	mutex_init(&bus.lock);
	ret = mn_program_rate(&bus);
	if (ret)
		return ret;
	bus.adap.owner = THIS_MODULE;
	bus.adap.algo = &mn_algorithm;
	bus.adap.retries = 3;
	bus.adap.timeout = HZ;
	strscpy(bus.adap.name, "MN I2C Adapter(ch3)");
	i2c_set_adapdata(&bus.adap, &bus);
	ret = i2c_add_adapter(&bus.adap);
	if (ret)
		return ret;
	ret = device_create_file(&bus.adap.dev, &dev_attr_mn_trace);
	if (ret)
		i2c_del_adapter(&bus.adap);
	return ret;
}

static void __exit mn_exit(void)
{
	device_remove_file(&bus.adap.dev, &dev_attr_mn_trace);
	i2c_del_adapter(&bus.adap);
}

module_init(mn_init);
module_exit(mn_exit);
MODULE_LICENSE("GPL");
MODULE_DESCRIPTION("Gerda MN I2C controller with VExpress register fixture");
