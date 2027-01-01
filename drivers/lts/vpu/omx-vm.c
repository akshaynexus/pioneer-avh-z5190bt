// SPDX-License-Identifier: GPL-2.0-only
/* Isolated ARM process support for the stock OpenMAX and GStreamer probes. */
#include "omx-vm.h"

extern void *mmap64(void *, u32, int, int, int, long long);
extern int mprotect(void *, u32, int), mincore(void *, u32, unsigned char *);
extern u32 alarm(u32), _G_VpuDecInfo[24];

enum {
	BOARD_SIZE = 56 << 20, BOARD_BASE = 0xa2800000, PAGE = 4096,
	RUN = 0x00, PC = 0x18,
	CODE = 0x100, WORK = 0x104, PARAM = 0x108,
};

static int vm, board_fd = -1, vpu_fd = -1, peer;
static unsigned char *arena;

/* The constructor always asks for a board mapping. Only these two symbols
 * are exported by this executable. No physical path reaches the kernel.
 */
int open(const char *name, int flags, ...)
{
	CHECK(vm);
	if (!strcmp(name, "/dev/mem")) {
		CHECK(flags == 0x101002 && !arena && board_fd < 0);
		board_fd = open64("/dev/zero", 2);
		CHECK(board_fd >= 0);
		return board_fd;
	}
	CHECK(!strcmp(name, "/dev/vpu") && flags == 2 && vpu_fd < 0);
	vpu_fd = open64(name, flags);
	return vpu_fd;
}

void *mmap(void *start, u32 len, int prot, int flags, int fd, u32 offset)
{
	if (board_fd >= 0 && fd == board_fd) {
		unsigned char *base;

		CHECK(vm && !start && len == BOARD_SIZE && prot == 3 && flags == 1);
		CHECK(offset == BOARD_BASE);
		board_fd = -1;
		/* Guard both ends of the constructor's private workspace. */
		base = mmap64(0, len + 2 * PAGE, 0, 0x22, -1, 0);
		CHECK(base != (void *)-1);
		arena = base + PAGE;
		CHECK(!mprotect(arena, len, 3));
		return arena;
	}
	CHECK((fd == -1 && (flags & 0x20)) || (fd >= 0 && fd == vpu_fd));
	return mmap64(start, len, prot, flags, fd, offset);
}

void omx_vm_init(void)
{
	int fd = open64("/sys/class/misc/vpu/vm_irq", 1);

	CHECK(fd >= 0 && !close(fd));
	vm = 1;
	alarm(20);
	CHECK(!setenv("OMX_BELLAGIO_REGISTRY", "/vpu-omx/registry", 1));
	CHECK(!setenv("BELLAGIO_SEARCH_PATH", "/vpu-omx", 1));
}

void omx_boot_start(void)
{
	CHECK(!vdi_init(0) && !vdi_read_register(0, PC));
	peer = fork();
	CHECK(peer >= 0);
	if (!peer) {
		/* Acknowledge only VPU_Init's boot request in the RAM registers. */
		alarm(8);
		while (vdi_read_register(0, RUN) != 1)
			usleep(1000);
		CHECK(vdi_read_register(0, BUSY) == 1 && !vdi_read_register(0, COMMAND));
		vdi_write_register(0, PC, 1);
		vdi_write_register(0, BUSY, 0);
		_exit(0);
	}
}

void omx_boot_check(void)
{
	int status;

	CHECK(waitpid(peer, &status, 0) == peer && !status);
	CHECK(arena && _G_VpuDecInfo[18] == (u32)arena && _G_VpuDecInfo[20] == BOARD_SIZE);
	CHECK(_G_VpuDecInfo[22] == BOARD_BASE);
	CHECK(vdi_read_register(0, CODE) == _G_VpuDecInfo[3]);
	CHECK(vdi_read_register(0, WORK) == _G_VpuDecInfo[4]);
	CHECK(vdi_read_register(0, PARAM) == _G_VpuDecInfo[5]);
}

const unsigned char *omx_ring(u32 start, u32 bytes)
{
	u32 addr = _G_VpuDecInfo[17] + start;

	CHECK(start == _G_VpuDecInfo[6] && bytes <= BOARD_SIZE);
	CHECK(addr >= (u32)arena && addr - (u32)arena <= BOARD_SIZE - bytes);
	return (const unsigned char *)addr;
}

void omx_vm_release(void)
{
	unsigned char page;

	CHECK(mincore(arena, PAGE, &page) == -1 && *__errno_location() == 12);
	CHECK(!munmap(arena - PAGE, PAGE) && !munmap(arena + BOARD_SIZE, PAGE));
	CHECK(!vdi_get_instance_num(0) && !vdi_release(0));
}
