// SPDX-License-Identifier: GPL-2.0-only
// Link directly to the stock ARM VDI library in the initramfs.
#include "vpu-test.h"

extern int vdi_set_bit_firmware_to_pm(u32, const u16 *);
extern int vdi_hw_reset(u32), vdi_set_clock_gate(u32, u32), vdi_get_clock_gate(u32);
extern int getpid(void), fcntl(int, int, ...);
extern int vdi_lock(u32);
extern void SetPendingInst(u32, void *);
extern void *GetPendingInst(u32), *vdi_get_instance_pool(u32);
extern u32 alarm(u32);
typedef void (*handler_t)(int);
extern handler_t signal(int, handler_t);

static u16 words[512];
struct step {
	u32 index, size, offset;
};
#include "vpu-vectors.h"

static void check_allocator(int fd)
{
	struct buffer video = {0}, slots[6] = {0};

	CHECK(ioctl(fd, 0x5608, 0) == -1 && *__errno_location() == 14);
	CHECK(ioctl(fd, 0x5608, &video) == 0);
	CHECK(video.size == 3 * 1024 * 1024 && video.offset && video.cookie && !video.user);
	CHECK(!(video.offset & 16383));
	_Static_assert(sizeof(steps) / sizeof(steps[0]) == 21, "stock allocation cases");
	for (u32 i = 0; i < sizeof(steps) / sizeof(steps[0]); i++) {
		const struct step *s = &steps[i];
		struct buffer *b = &slots[s->index];

		if (!s->size) {
			CHECK(b->offset == video.offset + s->offset);
			CHECK(ioctl(fd, 0x5601, b) == 0);
		} else {
			*b = (struct buffer){ .size = s->size };
			if (s->offset == 0xffffffffU) {
				CHECK(ioctl(fd, 0x5600, b) == -1 && *__errno_location() == 12);
				continue;
			}
			CHECK(ioctl(fd, 0x5600, b) == 0);
			CHECK(b->size == s->size && b->offset == video.offset + s->offset);
			CHECK(b->cookie && !b->user && b->size <= video.size - s->offset);
			if (b->size == video.size) {
				struct buffer common = { .size = 4096 };

				CHECK(ioctl(fd, 0x5606, &common) == -1 && *__errno_location() == 14);
			}
		}
	}
	SAY("Gerda VPU: 21 stock video memory operations matched");
}

/* Linux ARM EABI values. These tests link the receiver's libc directly. */
enum { WAIT_IRQ = 0x5602, ETIME = 62, SIGIO = 29, F_SETOWN = 8, F_SETFL = 4,
       O_ASYNC = 0x2000 };
static volatile int notified;

static void on_irq(int sig)
{
	notified = sig;
}

/* Inject a dispatch only. The caller supplies status and reason values. */
void trigger(void)
{
	int fd = open("/sys/class/misc/vpu/vm_irq", 1);

	CHECK(fd >= 0 && write(fd, "1", 1) == 1);
	CHECK(close(fd) == 0);
}

void check_staged(void)
{
	char text[8];
	int param = open("/sys/module/vpu/parameters/firmware_bytes", 0);

	CHECK(param >= 0 && read(param, text, sizeof(text)) == 5);
	CHECK(text[0] == '1' && text[1] == '0' && text[2] == '3' && text[3] == '6');
	CHECK(close(param) == 0);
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

/* One file owns the instance, another holds a mapping of the library
 * pool. A normal CLOSE_CTX must leave library bookkeeping to userspace.
 */
static void check_abandoned(int fd)
{
	struct buffer pool = { .size = 131252 };
	u32 context[] = { 0, 3, 0 };
	u32 *p, fuse = 0xffffffff;
	int owner = open("/dev/vpu", 2);

	CHECK(owner >= 0);
	CHECK(ioctl(fd, 0x560c, 0) == -1 && *__errno_location() == 14);
	CHECK(ioctl(fd, 0x560c, &fuse) == (int)GATE_RESULT && fuse == FUSE_RESULT);
	CHECK(ioctl(fd, 0x5607, 0) == 0);
	CHECK(read(fd, &fuse, 4) == -1 && *__errno_location() == 1);
	CHECK(ioctl(fd, 0x5605, &pool) == 0);
	p = mmap(0, pool.size, 3, 1, fd, pool.offset);
	CHECK(p != (void *)-1);
	p[0] = 9;
	p[3 * 32768 / 4] = 1;
	p[131072 / 4] = 3;
	CHECK(ioctl(owner, 0x5609, context) == 0 && context[2] == 1);
	CHECK(ioctl(fd, 0x560a, context) == -1);
	CHECK(ioctl(owner, 0x560a, context) == 0 && context[2] == 0);
	CHECK(p[3 * 32768 / 4] == 1 && p[131072 / 4] == 3);
	CHECK(ioctl(owner, 0x5609, context) == 0 && context[2] == 1);
	CHECK(close(owner) == 0);
	CHECK(ioctl(fd, 0x560b, context) == 0 && context[2] == 0);
	CHECK(p[0] == 9 && !p[3 * 32768 / 4] && p[131072 / 4] == 2);
	for (u32 i = 1; i <= 4; i++)
		CHECK(p[pool.size / 4 - i] == ABANDONED_WORD);
	/* Opening another view must preserve a surviving client's live pool. */
	u32 *view = mmap(0, pool.size, 3, 1, fd, pool.offset);
	CHECK(view != (void *)-1 && view[0] == 9 && view[131072 / 4] == 2);
	CHECK(munmap(view, pool.size) == 0);
	CHECK(munmap(p, pool.size) == 0);
	/* A registered context also prevents reset, even without a VMA. */
	context[1] = 1;
	CHECK(ioctl(fd, 0x5609, context) == 0);
	view = mmap(0, pool.size, 3, 1, fd, pool.offset);
	CHECK(view != (void *)-1 && view[0] == 9 && view[131072 / 4] == 2);
	CHECK(munmap(view, pool.size) == 0 && ioctl(fd, 0x560a, context) == 0);
	SAY("AVH-VPU-RECOVERY-PASS");
}

/* Reproduce a client exiting between the library's lock and its completion
 * call. An observer keeps the device open across both VDI sessions.
 */
static void check_restart(void)
{
	int observer = open("/dev/vpu", 2), status;
	int child = fork();

	CHECK(observer >= 0 && child >= 0);
	if (!child) {
		CHECK(vdi_init(0) == 0 && vdi_open_instance(0, 0) == 0);
		CHECK(vdi_lock(0) == 0);
		SetPendingInst(0, vdi_get_instance_pool(0));
		CHECK(GetPendingInst(0));
		_exit(0);
	}
	CHECK(waitpid(child, &status, 0) == child && !status);
	alarm(5); /* Stock vdi_lock retries a busy mutex nearly indefinitely. */
	CHECK(vdi_init(0) == 0);
	CHECK(!GetPendingInst(0) && !vdi_get_instance_num(0));
	CHECK(vdi_open_instance(0, 0) == 0 && vdi_close_instance(0, 0) == 0);
	CHECK(vdi_release(0) == 0);
	alarm(0);
	CHECK(close(observer) == 0);
	SAY("AVH-VPU-RESTART-PASS");
}

/* Isolate the OMX component's workspace adapter from ordinary VDI calls. */
static void check_omx(char *path)
{
	extern int execve(const char *, char *const *, char *const *);
	char *args[] = { path, 0 };
	char *env[] = { "LD_LIBRARY_PATH=/vpu-omx:/lib", 0 };
	int child = fork(), status;

	CHECK(child >= 0);
	if (!child) {
		execve(args[0], args, env);
		_exit(1);
	}
	CHECK(waitpid(child, &status, 0) == child && !status);
}

void _start(void)
{
	struct buffer a = { .size = 8193 }, b = { .size = 4096 }, common = {0};
	struct buffer other = {0}, pool = {0}, video = {0};
	int fd, param;
	char text[8];
	unsigned char *map;

	/* Never run the register stimuli on a physical binding. */
	fd = open("/sys/class/misc/vpu/vm_irq", 1);
	CHECK(fd >= 0 && close(fd) == 0);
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
	/* Repeat descriptor queries take output-only buffers. */
	CHECK(ioctl(fd, 0x5608, &video) == 0);
	CHECK(ioctl(fd, 0x5605, &pool) == 0);
	CHECK(pool.size == 131252 && pool.offset >= video.offset + video.size);
	CHECK(ioctl(fd, 0x5606, &other) == 0);
	CHECK(other.offset == common.offset && other.size == common.size);
	CHECK(common.offset == video.offset && a.offset == common.offset + 156 * 16384);
	CHECK(b.offset == a.offset + 16384);
	CHECK(mmap(0, video.size, 3, 1, fd, video.offset) == (void *)-1);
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
	struct buffer live = { .size = 4096 };
	CHECK(ioctl(fd, 0x5600, &live) == 0 && live.offset != other.offset);
	CHECK(ioctl(fd, 0x5601, &live) == 0);
	CHECK(map[0] == 0x5a);
	CHECK(munmap(map, other.size) == 0);
	/* The old offset becomes available again only after the last unmap.
	 * Reusing it must never expose data from the previous allocation.
	 */
	live = (struct buffer){ .size = 4096 };
	CHECK(ioctl(fd, 0x5600, &live) == 0 && live.offset == other.offset);
	map = mmap(0, live.size, 3, 1, fd, live.offset);
	CHECK(map != (void *)-1);
	for (u32 i = 0; i < live.size; i++)
		CHECK(!map[i]);
	CHECK(munmap(map, live.size) == 0);
	CHECK(ioctl(fd, 0x5601, &live) == 0);
	CHECK(write(fd, words, sizeof(words)) == -1);

	for (u32 i = 0; i < 512; i++)
		words[i] = (u16)(i * 37);
	CHECK(vdi_set_bit_firmware_to_pm(0, words) == 0);
	check_staged();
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
	check_allocator(fd);
	check_abandoned(fd);
	CHECK(close(fd) == 0);
	param = open("/sys/module/vpu/parameters/firmware_bytes", 0);
	CHECK(param >= 0 && read(param, text, sizeof(text)) == 2 && text[0] == '0');
	CHECK(close(param) == 0);
	check_decoder();
	check_restart();
	check_omx("/vpu-omx/test");
	check_omx("/vpu-omx/gst-test");
	SAY("AVH-VPU-PASS");
	_exit(0);
}
