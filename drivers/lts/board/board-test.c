// SPDX-License-Identifier: GPL-2.0-only
/* ARM guest only. Use the built kernel's UAPI and the stock glibc. */
#include <asm/termios.h>
#include <linux/errno.h>
#include <linux/fcntl.h>
#include <linux/gpio.h>
#include <linux/mii.h>
#include <linux/serial.h>
#include <linux/sockios.h>
#include <mtd/mtd-abi.h>

extern int open(const char *, int, ...), close(int), ioctl(int, unsigned long, ...);
extern int socket(int, int, int);
extern int read(int, void *, unsigned int), write(int, const void *, unsigned int);
extern int fork(void), waitpid(int, int *, int);
extern int lseek(int, int, int), strcmp(const char *, const char *);
extern int snprintf(char *, unsigned int, const char *, ...);
extern int *__errno_location(void);
extern void _exit(int) __attribute__((noreturn));

#define SAY(s) write(1, s "\n", sizeof(s))
#define STR1(x) #x
#define STR(x) STR1(x)
#define CHECK(c) do { if (!(c)) { SAY("Board failure at " STR(__LINE__) " " #c); _exit(1); } } while (0)

/* Use the ARM32 ifreq layout. Only the stock loader and glibc binary are
 * available in this guest, so there is no target libc sys/socket.h header.
 */
static void mdio(void)
{
	struct {
		char name[16];
		union {
			struct mii_ioctl_data mii;
			void *data;
			char reserved[16];
		};
	} req = { .name = "eth0" };
	struct ethtool_drvinfo info = { .cmd = ETHTOOL_GDRVINFO };
	char observed[16] = {}, expected[16];
	unsigned int id;
	int fd = socket(2 /* AF_INET */, 2 /* SOCK_DGRAM */, 0);
	int phy;

	_Static_assert(sizeof(req) == 32, "ARM32 ifreq");
	CHECK(fd >= 0);
	/* The 3.14.19 SMSC driver selects the internal PHY at address 1.
	 * SIOCGMIIPHY returns that address and reads the requested register.
	 */
	req.mii.reg_num = MII_PHYSID1;
	CHECK(!ioctl(fd, SIOCGMIIPHY, &req) && req.mii.phy_id == 1);
	id = (unsigned int)req.mii.val_out << 16;
	req.mii.reg_num = MII_PHYSID2;
	CHECK(!ioctl(fd, SIOCGMIIREG, &req));
	id |= req.mii.val_out;
	CHECK(id && id != ~0U);
	CHECK(snprintf(expected, sizeof(expected), "0x%08x\n", id) == 11);
	phy = open("/sys/class/net/eth0/phydev/phy_id", O_RDONLY);
	CHECK(phy >= 0 && read(phy, observed, sizeof(observed)) == 11);
	CHECK(!strcmp(expected, observed) && !close(phy));
	req.mii.reg_num = MII_BMSR;
	CHECK(!ioctl(fd, SIOCGMIIREG, &req));
	CHECK(req.mii.val_out & BMSR_100FULL);
	req.data = &info;
	CHECK(!ioctl(fd, SIOCETHTOOL, &req));
	CHECK(!strcmp(info.driver, "smsc911x") && !strcmp(info.bus_info, "smsc911x.0"));
	CHECK(!close(fd));
	SAY("AVH-GERDA-MDIO-PASS");
}

#include "gpio-test.h"

static int gpio_open(struct gpiochip_info *info)
{
	int chip = -1;

	gpio_vm_only();
	for (int i = 0; i < 32; i++) {
		char path[32];

		snprintf(path, sizeof(path), "/dev/gpiochip%d", i);
		chip = open(path, O_RDONLY);
		if (chip < 0)
			continue;
		CHECK(!ioctl(chip, GPIO_GET_CHIPINFO_IOCTL, info));
		if (!strcmp(info->label, "gerdac-gpio"))
			break;
		close(chip);
		chip = -1;
	}
	CHECK(chip >= 0 && info->lines == 195);
	return chip;
}

static void gpio(void)
{
	struct gpiochip_info info;
	int chip = gpio_open(&info);

	/* Read back the boot latch as-is before any test reconfigures it. */
	struct gpio_v2_line_request boot = {
		.offsets = { 128 }, .num_lines = 1, .consumer = "gerda-boot",
	};
	struct gpio_v2_line_info line = { .offset = 128 };
	struct gpio_v2_line_values latch = { .mask = 1 };

	CHECK(!ioctl(chip, GPIO_V2_GET_LINEINFO_IOCTL, &line));
	CHECK(line.flags & GPIO_V2_LINE_FLAG_OUTPUT);
	CHECK(!ioctl(chip, GPIO_V2_GET_LINE_IOCTL, &boot));
	CHECK(!ioctl(boot.fd, GPIO_V2_LINE_GET_VALUES_IOCTL, &latch));
	CHECK(latch.bits == 1 && !close(boot.fd));
	SAY("AVH-GERDA-GPIO-BOOT-PASS");

	gpio_ownership(chip);
	for (unsigned int pin = 0; pin <= info.lines; pin++) {
		struct gpio_v2_line_request req = {
			.offsets = { pin }, .num_lines = 1, .consumer = "gerda-test",
			.config = {
				.flags = GPIO_V2_LINE_FLAG_OUTPUT, .num_attrs = 1,
				.attrs = {{ .attr = {
					.id = GPIO_V2_LINE_ATTR_ID_OUTPUT_VALUES,
					.values = 1,
				}, .mask = 1 }},
			},
		};
		struct gpio_v2_line_values val = { .mask = 1 };
		struct gpio_v2_line_config input = { .flags = GPIO_V2_LINE_FLAG_INPUT };
		int rc;

		if (pin == 150) /* The backup controller owns the power latch. */
			continue;
		rc = ioctl(chip, GPIO_V2_GET_LINE_IOCTL, &req);
		if (pin == info.lines) {
			CHECK(rc < 0 && *__errno_location() == EINVAL);
			break;
		}
		CHECK(!rc && req.fd >= 0);
		if (!pin) {
			struct gpio_v2_line_request other = req;

			CHECK(ioctl(chip, GPIO_V2_GET_LINE_IOCTL, &other) < 0);
			CHECK(*__errno_location() == EBUSY);
		}
		CHECK(!ioctl(req.fd, GPIO_V2_LINE_GET_VALUES_IOCTL, &val) && val.bits == 1);
		val.bits = 0;
		CHECK(!ioctl(req.fd, GPIO_V2_LINE_SET_VALUES_IOCTL, &val));
		val.bits = 1;
		CHECK(!ioctl(req.fd, GPIO_V2_LINE_GET_VALUES_IOCTL, &val) && !val.bits);
		val.bits = 1;
		CHECK(!ioctl(req.fd, GPIO_V2_LINE_SET_VALUES_IOCTL, &val));
		CHECK(!ioctl(req.fd, GPIO_V2_LINE_SET_CONFIG_IOCTL, &input));
		CHECK(!ioctl(req.fd, GPIO_V2_LINE_GET_VALUES_IOCTL, &val));
		CHECK(val.bits == (pin == 0 || pin == 31 || pin == 194));
		CHECK(ioctl(req.fd, GPIO_V2_LINE_SET_VALUES_IOCTL, &val) < 0);
		CHECK(*__errno_location() == EPERM);
		CHECK(!close(req.fd));
	}
	gpio_vectors(chip);
	gpio_concurrent(chip);
	CHECK(!close(chip));
	SAY("AVH-GERDA-GPIO-CDEV-PASS");
}

extern int sscanf(const char *, const char *, ...);
extern char *strstr(const char *, const char *);

/* The board fixture boots either one or two online CPUs. Check the
 * descriptor exported by TIOCGSERIAL and the second named SIOEXT line.
 */
static unsigned int serial_irqs(int irq, const char *name)
{
	char buf[8192], *line = buf;
	int fd = open("/proc/interrupts", O_RDONLY), n, used = 0;

	CHECK(fd >= 0);
	while ((n = read(fd, buf + used, sizeof(buf) - used - 1)) > 0)
		used += n;
	CHECK(n == 0 && !close(fd));
	buf[used] = 0;
	for (int i = 0; i < used; i++) {
		unsigned int cpu0, cpu1 = 0;
		int number;

		if (buf[i] != '\n')
			continue;
		buf[i] = 0;
		if (sscanf(line, " %d: %u %u", &number, &cpu0, &cpu1) >= 2 &&
		    (!irq || irq == number) && (!name || strstr(line, name)))
			return cpu0 + cpu1;
		line = buf + i + 1;
	}
	CHECK(0);
}

static void sio_fixed_port(int fd, const struct serial_struct *fixed)
{
#define FIELD(member) __builtin_offsetof(struct serial_struct, member)
	const unsigned int fields[] = {
		FIELD(irq), FIELD(port), FIELD(io_type), FIELD(iomem_base),
		FIELD(iomem_reg_shift), FIELD(hub6), FIELD(xmit_fifo_size), FIELD(type),
	};
#undef FIELD
	struct serial_struct copy = *fixed;

	CHECK(!ioctl(fd, TIOCSSERIAL, &copy));
	for (unsigned int i = 0; i < sizeof(fields) / sizeof(*fields); i++) {
		copy = *fixed;
		((unsigned char *)&copy)[fields[i]] ^= 1;
		CHECK(ioctl(fd, TIOCSSERIAL, &copy) == -1 && *__errno_location() == EINVAL);
	}
	CHECK(!ioctl(fd, TIOCGSERIAL, &copy));
	CHECK(copy.xmit_fifo_size == 64 && copy.irq == fixed->irq);
}

static void read_echo(int fd, const unsigned char *expected, unsigned int size)
{
	unsigned char rx[257];

	for (unsigned int pos = 0; pos < size; ) {
		unsigned int want = size - pos;
		int n = read(fd, rx, want < sizeof(rx) ? want : sizeof(rx));

		CHECK(n > 0);
		for (int j = 0; j < n; j++)
			CHECK(rx[j] == expected[pos + j]);
		pos += n;
	}
}

static void sio_flow(int fd, struct termios *line)
{
	struct gpiochip_info info;
	struct gpio_v2_line_request req = {
		.offsets = { 81 }, .num_lines = 1, .consumer = "sio-cts-test",
		.config.flags = GPIO_V2_LINE_FLAG_INPUT,
	};
	struct gpio_v2_line_values cts = { .mask = 1 };
	struct serial_icounter_struct before, after;
	int rts = TIOCM_RTS, queued, chip = gpio_open(&info);
	unsigned char tx[95];

	for (unsigned int i = 0; i < sizeof(tx); i++)
		tx[i] = 0x40 + i;
	line->c_cc[VSTART] = 0x11;
	line->c_cc[VSTOP] = 0x13;
	CHECK(!ioctl(fd, TCSETS, line));
	CHECK(!ioctl(chip, GPIO_V2_GET_LINE_IOCTL, &req));
	CHECK(!ioctl(fd, TIOCGICOUNT, &before));
	CHECK(!ioctl(fd, TIOCMBIC, &rts));
	CHECK(!ioctl(req.fd, GPIO_V2_LINE_GET_VALUES_IOCTL, &cts) && cts.bits == 1);
	CHECK(write(fd, tx, 4) == 4);
	CHECK(!ioctl(fd, TCFLSH, TCOFLUSH));
	CHECK(!ioctl(fd, TIOCOUTQ, &queued) && queued == 0);
	CHECK(write(fd, tx, sizeof(tx)) == (int)sizeof(tx));
	/* Stock handles x_char before checking GPIO 81. Both priority
	 * characters must overtake the entire stopped payload.
	 */
	CHECK(!ioctl(fd, TCXONC, TCIOFF));
	read_echo(fd, &line->c_cc[VSTOP], 1);
	CHECK(!ioctl(fd, TCXONC, TCION));
	read_echo(fd, &line->c_cc[VSTART], 1);
	CHECK(!ioctl(fd, TIOCOUTQ, &queued) && queued == (int)sizeof(tx));
	CHECK(!ioctl(fd, TIOCMBIS, &rts));
	CHECK(!ioctl(req.fd, GPIO_V2_LINE_GET_VALUES_IOCTL, &cts) && !cts.bits);
	read_echo(fd, tx, sizeof(tx));
	CHECK(!ioctl(fd, TIOCGICOUNT, &after));
	CHECK(after.tx - before.tx == 97 && after.rx - before.rx == 97);
	CHECK(before.overrun == after.overrun && before.buf_overrun == after.buf_overrun);
	CHECK(!close(req.fd) && !close(chip));
}

static void uart(const char *name, int fifo, int base)
{
	const unsigned int baud[] = { B9600, B115200, B921600 };
	unsigned char tx[257];
	struct serial_struct port;
	struct serial_icounter_struct before, after;
	struct termios line = { .c_cc = { [VTIME] = 15 } };
	unsigned int interrupts, tx_interrupts = 0;
	int enabled = TIOCM_LOOP | TIOCM_RTS, loop = TIOCM_LOOP;
	int fd = open(name, O_RDWR | O_NOCTTY);

	CHECK(fd >= 0 && !ioctl(fd, TIOCGSERIAL, &port));
	CHECK(port.line == 0 && port.xmit_fifo_size == fifo && port.baud_base == base);
	CHECK(port.irq > 0);
	interrupts = serial_irqs(port.irq, fifo == 64 ? "sioext-rx" : 0);
	if (fifo == 64) {
		tx_interrupts = serial_irqs(0, "sioext-tx");
		sio_fixed_port(fd, &port);
	}
	CHECK(!ioctl(fd, TIOCMBIS, &enabled));
	CHECK(!ioctl(fd, TIOCGICOUNT, &before));
	for (unsigned int i = 0; i < sizeof(baud) / sizeof(*baud); i++) {
		line.c_cflag = baud[i] | CS8 | CREAD | CLOCAL;
		CHECK(!ioctl(fd, TCSETS, &line));
		CHECK(!ioctl(fd, TCGETS, &line));
		CHECK((line.c_cflag & CBAUD) == baud[i]);
		for (unsigned int j = 0; j < sizeof(tx); j++)
			tx[j] = j + 37 * i;
		CHECK(write(fd, tx, sizeof(tx)) == (int)sizeof(tx));
		read_echo(fd, tx, sizeof(tx));
	}
	CHECK(!ioctl(fd, TIOCGICOUNT, &after));
	CHECK(after.tx - before.tx == 771 && after.rx - before.rx == 771);
	CHECK(after.overrun == before.overrun && after.buf_overrun == before.buf_overrun);
	CHECK(serial_irqs(port.irq, 0) > interrupts);
	if (fifo == 64) {
		CHECK(serial_irqs(0, "sioext-tx") > tx_interrupts);
		sio_flow(fd, &line);
	}
	CHECK(!ioctl(fd, TIOCMBIC, &loop));
	CHECK(!close(fd));
}

static void nor_sample(int fd)
{
	const int boundaries[] = { 256, 4096, 8192 };
	int sample = open("/rootfs.sample", O_RDONLY);

	CHECK(sample >= 0);
	for (unsigned int i = 0; i < sizeof(boundaries) / sizeof(*boundaries); i++) {
		unsigned char bytes[32], expected[32];
		int start = boundaries[i] - 7;

		CHECK(lseek(fd, start, 0) == start);
		CHECK(lseek(sample, start, 0) == start);
		CHECK(read(fd, bytes, sizeof(bytes)) == (int)sizeof(bytes));
		CHECK(read(sample, expected, sizeof(expected)) == (int)sizeof(expected));
		for (unsigned int n = 0; n < sizeof(bytes); n++)
			CHECK(bytes[n] == expected[n]);
	}
	CHECK(!close(sample));
}

static void nor(void)
{
	const unsigned int sizes[] = {
		0xb90000, 0x1400000, 0x1ae0000, 0x100000, 0x8000, 0x8000, 0x400000,
	};

	for (unsigned int i = 0; i < sizeof(sizes) / sizeof(*sizes); i++) {
		struct mtd_info_user info;
		unsigned char bytes[8];
		char path[32];
		int fd;

		snprintf(path, sizeof(path), "/dev/mtd%u", i);
		fd = open(path, O_RDONLY);
		CHECK(fd >= 0 && !ioctl(fd, MEMGETINFO, &info));
		CHECK(info.type == MTD_ROM && info.flags == (MTD_CAP_ROM | MTD_NO_ERASE));
		CHECK(info.size == sizes[i] && info.writesize == 1 && info.erasesize == 4096);
		if (i == 1)
			nor_sample(fd);
		CHECK(lseek(fd, info.size - 3, 0) == (int)info.size - 3);
		CHECK(read(fd, bytes, sizeof(bytes)) == 3);
		CHECK(read(fd, bytes, sizeof(bytes)) == 0);
		CHECK(!close(fd));
	}
}

void _start(void)
{
	int child, status;

	mdio();
	nor();
	gpio();
	/* Run both ports at once. Reopen each three times to check IRQ
	 * teardown, timer cancellation and FIFO reset across sessions.
	 */
	child = fork();
	CHECK(child >= 0);
	if (!child) {
		for (int i = 0; i < 3; i++)
			uart("/dev/ttySM0", 64, 3125000);
		SAY("AVH-GERDA-SIOEXT-TTY-PASS");
		_exit(0);
	}
	for (int i = 0; i < 3; i++)
		uart("/dev/ttyS0", 8, 6250000);
	SAY("AVH-GERDA-UART-TTY-PASS");
	CHECK(waitpid(child, &status, 0) == child && !status);
	SAY("AVH-GERDA-SERIAL-IRQ-PASS");
	_exit(0);
}
