// SPDX-License-Identifier: GPL-2.0-only
// Link directly to the stock ARM VDI library in the initramfs.
typedef unsigned int u32;
typedef unsigned short u16;
struct buffer {
	u32 size, offset, cookie;
	unsigned char *user;
};

extern int vdi_init(u32), vdi_release(u32);
extern int vdi_open_instance(u32, u32), vdi_close_instance(u32, u32);
extern int vdi_get_instance_num(u32);
extern int vdi_allocate_dma_memory(u32, struct buffer *);
extern void vdi_free_dma_memory(u32, struct buffer *);
extern int vdi_get_common_memory(u32, struct buffer *);
extern int vdi_set_bit_firmware_to_pm(u32, const u16 *);
extern int vdi_hw_reset(u32), vdi_set_clock_gate(u32, u32), vdi_get_clock_gate(u32);
extern int vdi_write_register(u32, u32, u32);
extern u32 vdi_read_register(u32, u32);
extern int VPU_WaitInterrupt(u32, int);
extern void VPU_ClearInterrupt(u32);
extern int open(const char *, int, ...), close(int), ioctl(int, u32, ...);
extern int write(int, const void *, u32), read(int, void *, u32);
extern int *__errno_location(void);
extern int fork(void), waitpid(int, int *, int), getpid(void), usleep(u32);
extern int fcntl(int, int, ...);
typedef void (*handler_t)(int);
extern handler_t signal(int, handler_t);
extern void _exit(int) __attribute__((noreturn));
extern void *mmap(void *, u32, int, int, int, u32);
extern int munmap(void *, u32);

#define STR1(x) #x
#define STR(x) STR1(x)
#define SAY(s) write(1, s "\n", sizeof(s))
#define CHECK(c) do { if (!(c)) { SAY("VPU FAIL line " STR(__LINE__) " " #c); _exit(1); } } while (0)

static u16 words[512];

/* Linux ARM EABI values. These tests link the receiver's libc directly. */
enum { WAIT_IRQ = 0x5602, ETIME = 62, SIGIO = 29, F_SETOWN = 8, F_SETFL = 4,
       O_ASYNC = 0x2000, STATUS = 0x10, CLEAR = 0x0c, REASON = 0x174 };
static volatile int notified;

static void on_irq(int sig)
{
	notified = sig;
}

/* Inject a dispatch only. The caller supplies status and reason values. */
static void trigger(void)
{
	int fd = open("/sys/class/misc/vpu/vm_irq", 1);

	CHECK(fd >= 0 && write(fd, "1", 1) == 1);
	CHECK(close(fd) == 0);
}

static void check_gate(int on)
{
	char text[8];
	int fd;

	CHECK(vdi_set_clock_gate(0, on) == 0);
	CHECK(vdi_get_clock_gate(0) == on);
	fd = open("/sys/module/vpu/parameters/clock_word", 0);
	CHECK(fd >= 0 && read(fd, text, sizeof(text)) == (on ? 4 : 2));
	CHECK(on ? (text[0] == '3' && text[1] == '8' && text[2] == '4') : text[0] == '0');
	CHECK(close(fd) == 0);
}

static void check_interrupts(int fd)
{
	int child, status;

	CHECK(ioctl(fd, WAIT_IRQ, 0) == -1 && *__errno_location() == ETIME);
	CHECK(VPU_WaitInterrupt(0, 10) == -1 && *__errno_location() == ETIME);
	CHECK(signal(SIGIO, on_irq) != (handler_t)-1);
	CHECK(fcntl(fd, F_SETOWN, getpid()) == 0);
	CHECK(fcntl(fd, F_SETFL, O_ASYNC) == 0);
	vdi_write_register(0, STATUS, 0);
	vdi_write_register(0, CLEAR, 0);
	trigger();
	CHECK(notified == SIGIO);
	CHECK(fcntl(fd, F_SETFL, 0) == 0);
	CHECK(vdi_read_register(0, CLEAR) == 0);
	/* Events coalesce until the next successful wait. */
	vdi_write_register(0, STATUS, 1);
	trigger();
	CHECK(vdi_read_register(0, CLEAR) == 1);
	CHECK(ioctl(fd, WAIT_IRQ, 0) == 0);
	CHECK(ioctl(fd, WAIT_IRQ, 0) == -1 && *__errno_location() == ETIME);

	vdi_write_register(0, CLEAR, 0);
	vdi_write_register(0, REASON, 0x40);
	child = fork();
	CHECK(child >= 0);
	if (!child) {
		usleep(50000);
		trigger();
		_exit(0);
	}
	/* The factory wrapper reads its own reason word and writes CLEAR. */
	CHECK(VPU_WaitInterrupt(0, 2000) == 0x40);
	CHECK(waitpid(child, &status, 0) == child && status == 0);
	CHECK(vdi_read_register(0, CLEAR) == 1);
	CHECK(vdi_read_register(0, REASON) == 0x40);
	VPU_ClearInterrupt(0);
	CHECK(vdi_read_register(0, REASON) == 0);
	CHECK(VPU_WaitInterrupt(0, 0) == -1);
	SAY("AVH-VPU-IRQ-PASS");
}

void _start(void)
{
	struct buffer a = { .size = 8193 }, b = { .size = 4096 }, common = {0};
	struct buffer other = {0};
	int fd, param;
	char text[8];
	unsigned char *map;

	CHECK(vdi_init(0) == 0);
	CHECK(vdi_get_instance_num(0) == 0);
	CHECK(vdi_get_common_memory(0, &common) == 0);
	CHECK(common.user && common.size == 2552064 && common.offset);
	for (u32 i = 0; i < 4; i++) {
		CHECK(vdi_open_instance(0, i) == 0);
		CHECK(vdi_get_instance_num(0) == (int)i + 1);
	}
	CHECK(vdi_allocate_dma_memory(0, &a) == 0);
	CHECK(vdi_allocate_dma_memory(0, &b) == 0);
	CHECK(a.size == 8193 && b.size == 4096 && a.user && b.user);
	CHECK(a.offset && a.cookie && a.offset != b.offset && b.offset != common.offset);
	for (u32 i = 0; i < a.size; i++)
		a.user[i] = (unsigned char)(i * 13 + 3);
	for (u32 i = 0; i < b.size; i++)
		b.user[i] = (unsigned char)(i * 7);
	for (u32 i = 0; i < a.size; i++)
		CHECK(a.user[i] == (unsigned char)(i * 13 + 3));
	for (u32 i = 0; i < b.size; i++)
		CHECK(b.user[i] == (unsigned char)(i * 7));

	fd = open("/dev/vpu", 2);
	CHECK(fd >= 0);
	check_gate(0);
	check_gate(1);
	CHECK(ioctl(fd, 0x5603, 0) == -1);
	vdi_write_register(0, STATUS, 1);
	vdi_write_register(0, CLEAR, 0);
	CHECK(vdi_hw_reset(0) == 0 && vdi_read_register(0, STATUS) == 1);
	trigger();
	CHECK(vdi_read_register(0, CLEAR) == 0); /* no PM record yet */
	CHECK(ioctl(fd, WAIT_IRQ, 0) == 0);
	other.size = common.size;
	CHECK(ioctl(fd, 0x5606, &other) == 0);
	CHECK(other.offset == common.offset);
	map = mmap(0, other.size, 3, 1, fd, other.offset);
	CHECK(map != (void *)-1);
	common.user[16] = 0xc3;
	CHECK(map[16] == 0xc3);
	CHECK(munmap(map, other.size) == 0);
	CHECK(mmap(0, a.size, 3, 1, fd, a.offset) == (void *)-1);
	CHECK(ioctl(fd, 0x5601, &a) == -1);
	/* The original library frees before munmap. A retired handle must not
	 * support new mappings, while existing VMAs retain their pages. */
	other.size = 4096;
	CHECK(ioctl(fd, 0x5600, &other) == 0);
	map = mmap(0, other.size, 3, 1, fd, other.offset);
	CHECK(map != (void *)-1);
	map[0] = 0x5a;
	CHECK(ioctl(fd, 0x5601, &other) == 0);
	CHECK(mmap(0, other.size, 3, 1, fd, other.offset) == (void *)-1);
	CHECK(map[0] == 0x5a);
	CHECK(munmap(map, other.size) == 0);
	CHECK(write(fd, words, sizeof(words)) == -1);

	for (u32 i = 0; i < 512; i++)
		words[i] = (u16)(i * 37);
	CHECK(vdi_set_bit_firmware_to_pm(0, words) == 0);
	param = open("/sys/module/vpu/parameters/firmware_bytes", 0);
	CHECK(param >= 0 && read(param, text, sizeof(text)) == 5);
	CHECK(text[0] == '1' && text[1] == '0' && text[2] == '3' && text[3] == '6');
	CHECK(close(param) == 0);
	check_interrupts(fd);
	trigger(); /* leave a pending interrupt to test last-close cleanup */
	CHECK(close(fd) == 0);
	vdi_free_dma_memory(0, &a);
	vdi_free_dma_memory(0, &b);
	for (int i = 3; i >= 0; i--) {
		CHECK(vdi_close_instance(0, i) == 0);
		CHECK(vdi_get_instance_num(0) == i);
	}
	CHECK(vdi_release(0) == 0);
	fd = open("/dev/vpu", 2);
	CHECK(fd >= 0 && ioctl(fd, WAIT_IRQ, 0) == -1 && *__errno_location() == ETIME);
	CHECK(close(fd) == 0);
	param = open("/sys/module/vpu/parameters/firmware_bytes", 0);
	CHECK(param >= 0 && read(param, text, sizeof(text)) == 2 && text[0] == '0');
	CHECK(close(param) == 0);
	SAY("AVH-VPU-PASS");
	_exit(0);
}
